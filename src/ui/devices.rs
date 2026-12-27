//! Réglages › Compte : synchro par le serveur relais (`relay`). Un compte (e-mail + mot de passe) relie
//! les PC ; un téléphone se jumelle par un QR code qui porte son jeton et la clé de chiffrement.

use super::settings::{FOOT, HINT};
use super::*;
use crate::relay::Device;

const BODY: Style = text(12.0, 400);
/// Côté du QR code, marge blanche comprise.
const QR: f32 = 196.0;
/// Hauteur d'un appareil dans la liste.
const DEVICE: f32 = 46.0;
/// La liste est redemandée quand la page est dessinée et qu'elle a plus de 30 s.
const DEVICES_OLD: f64 = 30_000.0;
const PASSWORD: &str = "Tes données seront rechiffrées et tes autres appareils déconnectés : tu t'y reconnecteras avec le \
nouveau mot de passe. Un appareil perdu ne pourra plus rien lire de nouveau.";
/// Temps pour confirmer un retrait.
const CONFIRM: f64 = 3_000.0;

/// État de la synchro montré par la page.
#[derive(Default)]
pub struct SyncView {
    /// serveur joignable ; `None` tant qu'on n'en sait rien
    pub online: Option<bool>,
    /// jeton refusé par le serveur
    pub refused: bool,
    /// une demande est en cours
    pub busy: bool,
    pub error: Option<String>,
    /// le serveur refuse les changements d'ici, et pourquoi
    pub stuck: Option<String>,
    /// formulaire du mot de passe ouvert
    password: bool,
    /// il vient d'être changé
    changed: bool,
    /// QR code du lien de jumelage : côté, modules (ligne par ligne)
    pub qr: Option<(usize, Vec<bool>)>,
    /// adresse du compte connecté
    pub email: String,
    /// appareils du compte, une fois la liste reçue
    pub devices: Option<Vec<Device>>,
    /// heure à partir de laquelle redemander la liste
    pub devices_at: f64,
    pub devices_error: Option<String>,
    /// appareil dont le retrait attend une seconde pression, et jusqu'à quand
    confirm: Option<(String, f64)>,
    /// appareil en cours de retrait
    removing: Option<String>,
}

impl SyncView {
    /// Lien de jumelage reçu : on en fait le QR code.
    pub fn show_link(&mut self, link: &str) {
        self.busy = false;
        match qr_cells(link) {
            Some(q) => {
                self.qr = Some(q);
                self.error = None;
            }
            None => self.error = Some("QR code impossible à créer".into()),
        }
    }

    pub fn password_done(&mut self) {
        (self.password, self.changed, self.error, self.devices, self.devices_at) = (false, true, None, None, 0.0);
    }

    pub fn got_devices(&mut self, r: Result<Vec<Device>, String>) {
        // Une liste déjà affichée reste en cas d'échec ; l'erreur d'un retrait reste aussi, jusqu'au prochain.
        if self.devices.is_none() {
            self.devices_error = r.as_ref().err().cloned();
        }
        if let Ok(l) = r {
            self.devices = Some(l);
        }
    }

    /// Réponse à une demande de retrait.
    pub fn removed(&mut self, r: Result<String, String>) {
        self.removing = None;
        match r {
            Ok(id) => {
                self.devices_error = None;
                if let Some(l) = &mut self.devices {
                    l.retain(|d| d.id != id);
                }
            }
            Err(e) => self.devices_error = Some(format!("Appareil non retiré : {e}")),
        }
    }
}

/// QR code d'un texte : côté, modules (ligne par ligne).
pub(super) fn qr_cells(text: &str) -> Option<(usize, Vec<bool>)> {
    use qrcodegen::{QrCode, QrCodeEcc};
    let q = QrCode::encode_text(text, QrCodeEcc::Low).ok()?;
    let n = q.size() as usize;
    Some((n, (0..n * n).map(|i| q.get_module((i % n) as i32, (i / n) as i32)).collect()))
}

/// QR code sur fond blanc arrondi, centré dans `q` (carré).
pub(super) fn draw_qr(cv: &mut Canvas, q: &Rect, n: usize, cells: &[bool]) {
    cv.fill(q, 12.0, Color::hex(0xffffff));
    let m = ((q.w - 16.0) / n as f32).floor();
    let x0 = q.x + (q.w - m * n as f32) / 2.0;
    let y0 = q.y + (q.h - m * n as f32) / 2.0;
    for (i, _) in cells.iter().enumerate().filter(|(_, on)| **on) {
        let cell = Rect::new(x0 + m * (i % n) as f32, y0 + m * (i / n) as f32, m, m);
        cv.fill(&cell, 0.0, Color::hex(0x101018));
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum SyncDo {
    Login,
    Signup,
    Pair,
    HideQr,
    /// montrer ou cacher le formulaire du mot de passe, puis le valider
    Password,
    SetPassword,
    /// retirer un appareil du compte (son identifiant)
    Remove(String),
    Stop,
}

impl Ui {
    /// Des changements sont arrivés d'un autre appareil.
    pub fn synced(&mut self) {
        self.reload_note();
        // Thème ou accent ont pu changer.
        self.t = Theme::new(&self.m.settings);
        self.retint(false);
        self.next = 0.0;
    }

    /// Page Compte : profil et amis, puis synchro, appareils et téléphone.
    pub(super) fn devices_page(&mut self, cv: &mut Canvas, r: &Rect) -> f32 {
        if !self.m.sync_on() || self.sync.refused {
            return self.sync_page(cv, r);
        }
        let h = self.friends_page(cv, r) + 12.0;
        h + self.sync_page(cv, &Rect::new(r.x, r.y + h, r.w, r.h))
    }

    fn sync_page(&mut self, cv: &mut Canvas, r: &Rect) -> f32 {
        let on = self.m.sync_on();
        let s = &self.sync;
        let pending = self.m.sync_pending();
        let intro = if !on {
            "Tes tâches, rappels, notes et modes, ainsi que le thème et l'accent, se retrouvent sur tes autres PC et \
             ton téléphone. Ils passent chiffrés par le serveur, qui ne peut pas les lire.\n\n\
             Le mot de passe sert aussi de clé de chiffrement : sans lui, personne (pas même le serveur) ne peut \
             relire ces données. Il ne peut pas être réinitialisé.\n\n\
             Avec un compte, tu peux aussi choisir un pseudo, ajouter des amis et toquer chez eux."
                .to_string()
        } else if s.refused {
            "Ce PC n'a plus accès au compte de synchro. Désactive puis reconnecte-toi.".to_string()
        } else {
            let wait = match pending {
                0 => String::new(),
                1 => " 1 changement attend d'être envoyé.".into(),
                n => format!(" {n} changements attendent d'être envoyés."),
            };
            let who = if s.email.is_empty() { String::new() } else { format!(" ({})", s.email) };
            match s.online {
                Some(true) if s.stuck.is_some() && pending > 0 => {
                    format!("Synchro en panne : {}.{wait}", s.stuck.as_deref().unwrap_or("").trim_end_matches('.'))
                }
                Some(true) => format!("Synchronisé avec {}{who}.{wait}", crate::relay::HOST),
                Some(false) => format!("Serveur injoignable : les changements partiront dès son retour.{wait}"),
                None => "Connexion au serveur…".into(),
            }
        };
        let w = r.w - 31.6;
        let l = cv.layout(&intro, &BODY, w, true);
        let lh = l.as_ref().map_or(0.0, |l| l.h);
        let err = s.error.clone();
        let qr = if on { s.qr.clone() } else { None };
        // Sans adresse (jumelé par QR code), rien ne permet de vérifier le mot de passe.
        let can = on && !s.refused && !s.email.is_empty();
        let (open, changed) = (s.password, s.changed);
        self.fields[SYNC_PW].set_hint(if can && open { "Mot de passe actuel" } else { "Mot de passe" });
        let say = if open { PASSWORD } else { "Mot de passe changé. Reconnecte tes autres appareils avec le nouveau." };
        let hint = if can && (open || changed) { cv.layout(say, &HINT, w, true) } else { None };
        let hint_h = hint.as_ref().map_or(0.0, |l| l.h + 10.0);
        let pass = if !can { 0.0 } else { 12.0 + 34.0 + hint_h + if open { 84.0 } else { 0.0 } };
        let form = if on { 34.0 + 12.0 + 40.0 + 40.0 + pass } else { 34.0 * 3.0 + 8.0 + 12.0 };
        let h = 42.4 + lh + 12.0 + form + if err.is_some() { 22.0 } else { 0.0 } + if qr.is_some() { QR + 14.0 } else { 0.0 };
        let c = self.section(cv, Rect::new(r.x, r.y, r.w, h + FOOT + 6.0), "Synchro");
        let mut y = r.y + 42.4;
        if let Some(l) = &l {
            cv.draw(l, c.x, y, self.t.fg2);
        }
        y += lh + 12.0;
        let busy = self.sync.busy;
        if !on {
            for (i, f) in [SYNC, SYNC_PW].into_iter().enumerate() {
                let b = Rect::new(c.x, y + i as f32 * 42.0, c.w.min(360.0), 34.0);
                self.field_box(cv, &b, f, self.focus == Some(f));
                self.input(cv, f, &Rect::new(b.x + 11.0, b.y + 8.0, b.w - 22.0, b.h - 16.0), &text(12.5, 400));
            }
            y += 34.0 * 2.0 + 8.0 + 12.0;
            let label = if busy { "Un instant…" } else { "Se connecter" };
            let pw = cv.width("Se connecter", &text(13.0, 600)) + 32.0;
            self.primary_text(cv, Act::Sync(SyncDo::Login), label, &Rect::new(c.x, y, pw, 34.0));
            let gw = cv.width("Créer un compte", &text(13.0, 400)) + 32.0;
            self.ghost(cv, Act::Sync(SyncDo::Signup), "Créer un compte", &Rect::new(c.x + pw + 8.0, y, gw, 34.0));
        } else {
            let label = if busy { "Un instant…" } else { "Jumeler un téléphone" };
            let pw = cv.width("Jumeler un téléphone", &text(13.0, 600)) + 32.0;
            self.primary_text(cv, Act::Sync(SyncDo::Pair), label, &Rect::new(c.x, y, pw, 34.0));
            let gw = cv.width("Désactiver", &text(13.0, 400)) + 32.0;
            self.ghost(cv, Act::Sync(SyncDo::Stop), "Désactiver", &Rect::new(c.right() - gw, y, gw, 34.0));
            y += 34.0 + 12.0;
            let on = self.m.settings.phone_chat;
            self.switch(cv, "phoneChat", "Répondre au téléphone", "avec Claude Code (onglet Chat de l'appli)", on, &c, y);
            y += 40.0;
            let on = self.m.settings.phone_orders;
            self.switch(cv, "phoneOrders", "Obéir au téléphone", "verrouiller ce PC, démarrer ou arrêter un mode", on, &c, y);
            y += 6.0;
        }
        y += 34.0;
        if can {
            y += 12.0;
            if let Some(l) = &hint {
                cv.draw(l, c.x, y, self.t.fg3);
                y += hint_h;
            }
            if open {
                for (i, f) in [SYNC_PW, SYNC_NEW].into_iter().enumerate() {
                    let b = Rect::new(c.x, y + i as f32 * 42.0, c.w.min(360.0), 34.0);
                    self.field_box(cv, &b, f, self.focus == Some(f));
                    self.input(cv, f, &Rect::new(b.x + 11.0, b.y + 8.0, b.w - 22.0, b.h - 16.0), &text(12.5, 400));
                }
                y += 84.0;
                let label = if busy { "Un instant…" } else { "Changer" };
                let pw = cv.width("Un instant…", &text(13.0, 600)) + 32.0;
                self.primary_text(cv, Act::Sync(SyncDo::SetPassword), label, &Rect::new(c.x, y, pw, 34.0));
                let gw = cv.width("Annuler", &text(13.0, 400)) + 32.0;
                self.ghost(cv, Act::Sync(SyncDo::Password), "Annuler", &Rect::new(c.x + pw + 8.0, y, gw, 34.0));
            } else {
                let gw = cv.width("Changer le mot de passe", &text(13.0, 400)) + 32.0;
                self.ghost(cv, Act::Sync(SyncDo::Password), "Changer le mot de passe", &Rect::new(c.x, y, gw, 34.0));
            }
            y += 34.0;
        }
        if let Some(e) = err {
            cv.text(&e, &HINT, c.x, y + 7.0, c.w, Color::hex(0xff7b8a));
            y += 22.0;
        }
        if let Some((n, cells)) = qr {
            y += 14.0;
            let q = Rect::new(c.x, y, QR, QR);
            draw_qr(cv, &q, n, &cells);
            let tx = q.right() + 16.0;
            let tw = c.right() - tx;
            let say = "Scanne ce code avec l'appareil photo du téléphone, puis ouvre le lien avec Aeria.\n\n\
                       Il donne accès à tes données : ne le montre à personne. Il ne sert qu'une fois.";
            if let Some(l) = cv.layout(say, &BODY, tw, true) {
                cv.draw(&l, tx, y + 4.0, self.t.fg2);
            }
            let gw = cv.width("Masquer", &text(13.0, 400)) + 32.0;
            self.ghost(cv, Act::Sync(SyncDo::HideQr), "Masquer", &Rect::new(tx, q.bottom() - 34.0, gw, 34.0));
            y += QR;
        }
        y += FOOT + 6.0;
        if on && !self.sync.refused {
            y = self.devices_card(cv, r, y + 12.0);
        }
        // Appli Android : rouvre l'annonce (fonctions, QR code de téléchargement).
        let say = "Tâches, rappels, notes et assistant sur ton téléphone Android, synchronisés avec ce PC.";
        let l = cv.layout(say, &BODY, r.w - 31.6, true);
        let lh = l.as_ref().map_or(0.0, |l| l.h);
        let h = 42.4 + lh + 12.0 + 34.0 + FOOT + 6.0;
        let c = self.section(cv, Rect::new(r.x, y + 12.0, r.w, h), "Appli Android");
        let mut ly = y + 12.0 + 42.4;
        if let Some(l) = &l {
            cv.draw(l, c.x, ly, self.t.fg2);
        }
        ly += lh + 12.0;
        let gw = cv.width("Découvrir et installer", &text(13.0, 400)) + 32.0;
        self.ghost(cv, Act::PhoneOpen, "Découvrir et installer", &Rect::new(c.x, ly, gw, 34.0));
        y + 12.0 + h - r.y
    }

    /// Carte « Appareils connectés » ; renvoie son bord bas.
    fn devices_card(&mut self, cv: &mut Canvas, r: &Rect, top: f32) -> f32 {
        if self.now >= self.sync.devices_at {
            self.sync.devices_at = self.now + DEVICES_OLD;
            self.cmds.push(Cmd::SyncDevices(None));
        }
        let s = &self.sync;
        let list = s.devices.clone().unwrap_or_default();
        let (error, removing) = (s.devices_error.clone(), s.removing.clone());
        let confirm = s.confirm.clone().filter(|c| self.now < c.1);
        let others = list.iter().any(|d| !d.me);
        let note = match (&s.devices, others) {
            (None, _) if error.is_some() => "",
            (None, _) => "Chargement…",
            (_, true) => "Un appareil retiré ne reçoit plus rien, mais il garde ce qu'il a déjà.",
            (_, false) => "Aucun autre appareil pour l'instant.",
        };
        let w = r.w - 31.6;
        let l = if note.is_empty() { None } else { cv.layout(note, &HINT, w, true) };
        let lh = l.as_ref().map_or(0.0, |l| l.h + 8.0);
        let err_h = if error.is_some() { 22.0 } else { 0.0 };
        let h = 42.4 + DEVICE * list.len() as f32 + lh + err_h + FOOT;
        let c = self.section(cv, Rect::new(r.x, top, r.w, h), "Appareils connectés");
        let mut y = top + 42.4;
        for (i, d) in list.iter().enumerate() {
            if i > 0 {
                cv.rule(c.x, y, c.w, self.t.stroke);
            }
            let mut right = c.right();
            if d.me {
                let tag = "Cet appareil";
                let tw = cv.width(tag, &HINT);
                cv.text(tag, &HINT, right - tw, y + (DEVICE - HINT.line) / 2.0, tw + 2.0, self.t.fg3);
                right -= tw;
            } else {
                let label = if removing.as_ref() == Some(&d.id) {
                    "Un instant…"
                } else if confirm.as_ref().is_some_and(|c| c.0 == d.id) {
                    "Confirmer ?"
                } else {
                    "Retirer"
                };
                let bw = cv.width(label, &text(13.0, 400)) + 22.0;
                let b = Rect::new(right - bw, y + (DEVICE - 30.0) / 2.0, bw, 30.0);
                self.ghost(cv, Act::Sync(SyncDo::Remove(d.id.clone())), label, &b);
                right = b.x;
            }
            let room = right - c.x - 10.0;
            cv.text(&d.name, &text(12.5, 400), c.x, y + 6.0, room, self.t.fg);
            if d.created > 0 {
                let when = format!("Ajouté le {}", crate::clock::fmt_day(d.created));
                cv.text(&when, &HINT, c.x, y + 24.0, room, self.t.fg3);
            }
            y += DEVICE;
        }
        if let Some(e) = error {
            cv.text(&e, &HINT, c.x, y + 4.0, c.w, Color::hex(0xff7b8a));
            y += err_h;
        }
        if let Some(l) = &l {
            cv.draw(l, c.x, y + 4.0, self.t.fg3);
        }
        if let Some((_, until)) = confirm {
            self.soon(until - self.now);
        }
        top + h
    }

    pub(super) fn sync_do(&mut self, d: SyncDo) {
        if self.sync.busy && d != SyncDo::HideQr {
            return;
        }
        match d {
            SyncDo::Login | SyncDo::Signup => {
                let new = d == SyncDo::Signup;
                let email = self.fields[SYNC].text().trim().to_string();
                let password = self.fields[SYNC_PW].text();
                let (user, domain) = email.split_once('@').unwrap_or(("", ""));
                let problem = if user.is_empty() || !domain.contains('.') {
                    Some(("Indique ton adresse e-mail", SYNC))
                } else if password.is_empty() {
                    Some(("Indique ton mot de passe", SYNC_PW))
                } else if new && password.chars().count() < 8 {
                    Some(("Choisis un mot de passe d'au moins 8 caractères", SYNC_PW))
                } else {
                    None
                };
                if let Some((msg, f)) = problem {
                    self.sync.error = Some(msg.into());
                    self.set_focus(Some(f));
                    return;
                }
                self.fields[SYNC_PW].clear();
                self.set_focus(None);
                (self.sync.busy, self.sync.error) = (true, None);
                self.cmds.push(Cmd::SyncJoin { email, password, new });
            }
            SyncDo::Pair => {
                (self.sync.busy, self.sync.error, self.sync.qr) = (true, None, None);
                self.cmds.push(Cmd::SyncPair);
            }
            SyncDo::HideQr => self.sync.qr = None,
            SyncDo::Password => {
                let open = !self.sync.password;
                (self.sync.password, self.sync.changed, self.sync.error, self.sync.qr) = (open, false, None, None);
                self.fields[SYNC_PW].clear();
                self.fields[SYNC_NEW].clear();
                self.set_focus(open.then_some(SYNC_PW));
            }
            SyncDo::SetPassword => {
                let (old, new) = (self.fields[SYNC_PW].text(), self.fields[SYNC_NEW].text());
                let problem = if old.is_empty() {
                    Some(("Indique ton mot de passe actuel", SYNC_PW))
                } else if new.chars().count() < 8 {
                    Some(("Choisis un mot de passe d'au moins 8 caractères", SYNC_NEW))
                } else if new == old {
                    Some(("Choisis un mot de passe différent de l'actuel", SYNC_NEW))
                } else {
                    None
                };
                if let Some((msg, f)) = problem {
                    self.sync.error = Some(msg.into());
                    self.set_focus(Some(f));
                    return;
                }
                self.fields[SYNC_PW].clear();
                self.fields[SYNC_NEW].clear();
                self.set_focus(None);
                (self.sync.busy, self.sync.error) = (true, None);
                self.cmds.push(Cmd::SyncPassword { old, new });
            }
            SyncDo::Remove(id) => {
                let s = &mut self.sync;
                if s.removing.is_some() {
                    return;
                }
                if !s.confirm.as_ref().is_some_and(|c| c.0 == id && self.now < c.1) {
                    s.confirm = Some((id, self.now + CONFIRM));
                    return;
                }
                (s.confirm, s.devices_error, s.removing) = (None, None, Some(id.clone()));
                self.cmds.push(Cmd::SyncDevices(Some(id)));
            }
            SyncDo::Stop => {
                self.sync = SyncView::default();
                self.cmds.push(Cmd::SyncStop);
            }
        }
    }
}

/// Captures : compte connecté, avec des appareils inventés.
#[cfg(any(test, feature = "shot"))]
impl Ui {
    /// Formulaire du mot de passe, validé vide.
    pub fn password_demo(&mut self) {
        self.devices_demo(false);
        self.sync_do(SyncDo::Password);
        self.sync_do(SyncDo::SetPassword);
    }
    /// `sure` : un retrait attend d'être confirmé.
    pub fn devices_demo(&mut self, sure: bool) {
        self.m.sync_start(false);
        let d = |id: &str, name: &str, days: i64, me| Device { id: id.into(), name: name.into(), created: 1_797_000_000_000 - days * 86_400_000, me };
        self.sync = SyncView { online: Some(true), email: "camille@exemple.fr".into(), ..Default::default() };
        self.sync.got_devices(Ok(vec![d("a1", "PC-BUREAU", 5, true), d("b2", "PC-PORTABLE", 3, false), d("c3", "téléphone", 0, false)]));
        if sure {
            self.sync.confirm = Some(("b2".into(), f64::MAX));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::{Px, Surface};
    use crate::store::Store;

    #[test]
    fn mot_de_passe_change() {
        let dir = std::env::temp_dir().join(format!("aeria-page-mdp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut ui = Ui::new(Model::load(Store::at(dir.clone())));
        ui.devices_demo(false);
        ui.sync_do(SyncDo::Password);
        ui.fields[SYNC_PW].set_text("ancien mot");
        for bad in ["", "court", "ancien mot"] {
            ui.fields[SYNC_NEW].set_text(bad);
            ui.sync_do(SyncDo::SetPassword);
            assert!(ui.sync.error.is_some() && !ui.sync.busy, "{bad}");
        }
        ui.fields[SYNC_NEW].set_text("nouveau mot");
        ui.cmds.clear();
        ui.submit(SYNC_NEW);
        assert!(matches!(&ui.cmds[..], [Cmd::SyncPassword { old, new }] if old == "ancien mot" && new == "nouveau mot"));
        assert!(ui.sync.busy && ui.fields[SYNC_PW].text().is_empty() && ui.fields[SYNC_NEW].text().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn retrait_en_deux_pressions() {
        let dir = std::env::temp_dir().join(format!("aeria-page-appareils-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut ui = Ui::new(Model::load(Store::at(dir.clone())));
        ui.open_tab(Tab::Settings);
        ui.set_state(State::Panel, 0.0);
        ui.change_setting(Act::Page(super::super::settings::first_page("devices")));
        ui.devices_demo(false);
        let (mut cv, s) = (Canvas::new(1.0).unwrap(), Surface::new(1000, 900).unwrap());
        let mut draw = |ui: &mut Ui, now: f64| {
            cv.begin(&s, &Px { left: 0, top: 0, right: 1000, bottom: 900 }).unwrap();
            ui.draw(&mut cv, 0.0, 0.0, now);
            cv.end().unwrap();
        };
        let asked = |ui: &mut Ui| -> Vec<Option<String>> {
            std::mem::take(&mut ui.cmds).into_iter().filter_map(|c| if let Cmd::SyncDevices(r) = c { Some(r) } else { None }).collect()
        };

        // La page demande la liste, puis seulement quand elle a vieilli.
        draw(&mut ui, 1e5);
        draw(&mut ui, 1e5 + 100.0);
        assert_eq!(asked(&mut ui), [None]);
        draw(&mut ui, 1e5 + DEVICES_OLD);
        assert_eq!(asked(&mut ui), [None]);

        // Pas de bouton pour cet appareil-ci ; les autres en ont un.
        let has = |ui: &Ui, id: &str| ui.hits.iter().any(|h| h.act == Act::Sync(SyncDo::Remove(id.into())));
        assert!(!has(&ui, "a1") && has(&ui, "b2") && has(&ui, "c3"));

        // Une pression ne retire rien ; trop tard ou sur un autre appareil, il faut recommencer.
        let start = ui.now;
        ui.sync_do(SyncDo::Remove("b2".into()));
        ui.now = start + CONFIRM;
        ui.sync_do(SyncDo::Remove("b2".into()));
        ui.sync_do(SyncDo::Remove("c3".into()));
        assert_eq!(asked(&mut ui), []);
        ui.sync_do(SyncDo::Remove("c3".into()));
        assert_eq!(asked(&mut ui), [Some("c3".to_string())]);

        // Échec : l'appareil et l'erreur restent, même après la liste ; succès : il disparaît.
        ui.sync.removed(Err("serveur injoignable".into()));
        let l = ui.sync.devices.clone().unwrap();
        ui.sync.got_devices(Ok(l));
        assert_eq!((ui.sync.devices.as_ref().unwrap().len(), ui.sync.devices_error.is_some()), (3, true));
        ui.sync.removed(Ok("c3".into()));
        assert_eq!((ui.sync.devices.as_ref().unwrap().len(), ui.sync.devices_error.is_some()), (2, false));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
