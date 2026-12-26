//! Commande vocale côté interface : page « Voix » des Réglages, boutons
//! micro des champs, et pilule « Je t'écoute… » (état `Listen`) qui montre la phrase puis la réponse.
//! Le micro et la transcription sont dans `crate::voice`.

use super::*;
use crate::voice::Msg;

/// Modèles proposés : id, nom, taille (Mo), description.
const MODELS: [(&str, &str, u32, &str); 3] = [
    ("base", "Base", 60, "Très rapide (environ 0,5 s par phrase), mais il se trompe souvent, même sur « Aeria »."),
    ("small", "Small", 190, "Le bon compromis : environ 2 s par phrase, assez précis."),
    ("medium", "Medium", 540, "Le plus lourd : environ 6 s par phrase sur un PC courant (le double pour « Aeria, … » dit d’une traite)."),
];
/// Moteurs de la commande (Windows seulement) : id, nom, description.
const ENGINES: [(&str, &str, &str); 2] = [
    ("whisper", "Whisper (sur ce PC)", "Tout est transcrit par le modèle ci-dessous, sans rien envoyer."),
    ("groq", "En ligne (Groq)", "« Aeria » est reconnu par Windows sur ce PC ; la phrase qui suit est transcrite par Whisper large v3 chez Groq, avec la clé Groq du mode Gratuit (Réglages › Aeria). Aucun modèle à télécharger. Marque une courte pause après « Aeria »."),
];
const HINT: Style = text(11.0, 400);
const LABEL: Style = text(12.0, 400);
const RED: Color = Color::hex(0xff7a7a);
/// Pilule : largeurs compacte et avec texte, hauteur maximale (= `kPillMaxH`), réponse au plus.
const PILL_W: (f32, f32) = (190.0, 400.0);
const PILL_MAX_H: f32 = 300.0;
const ANSWER_MAX: f32 = 170.0;

/// État de l'écoute vu par l'interface.
#[derive(Default)]
pub struct VoiceView {
    pub state: &'static str,
    pct: u8,
    msg: String,
    models: Vec<&'static str>,
    /// modèle en cours de téléchargement
    getting: &'static str,
    /// un bouton micro vient d'être pressé : on attend que le micro écoute (ou dise pourquoi non)
    pending: bool,
    /// champ du bouton micro pressé : il recevra la phrase
    dictate: Option<usize>,
    armed: bool,
    /// « Supprimer » demande une seconde pression avant cette heure
    confirm: f64,
}

impl VoiceView {
    pub fn listening(&self) -> bool {
        self.state == "awake" || self.state == "working"
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Phase {
    #[default]
    Listening,
    Working,
    Thinking,
    Answering,
    Done,
}

/// Pilule « Aeria ».
#[derive(Default)]
pub struct Pill {
    phase: Phase,
    said: String,
    answer: String,
    /// une phrase est partie à l'assistante : la pilule attend sa réponse
    turn: bool,
    hover: bool,
    /// fermeture prévue
    close_at: Option<f64>,
    /// fermée (croix ou délai écoulé) : la fenêtre range le dock
    pub closed: bool,
    /// taille voulue (largeur, hauteur)
    pub size: (f32, f32),
}

impl Ui {
    // -------------------------------------------------------------- nouvelles du micro

    pub fn voice_news(&mut self, now: f64, m: Msg) {
        self.now = now;
        self.next = now;
        self.voice.models = m.models.clone();
        if self.voice.pending && m.state != "loading" {
            self.voice.pending = false;
            if m.state == "error" {
                self.say(if m.msg.is_empty() { "Erreur du micro." } else { &m.msg });
            }
            if m.state == "nomodel" {
                // le bouton ne peut rien sans le modèle : on montre où le télécharger
                self.say("Choisis et télécharge d’abord un modèle vocal.");
                self.open_tab(Tab::Settings);
                self.change_setting(Act::Page(settings::first_page("voice")));
                self.cmds.push(Cmd::Open);
            }
        }
        let in_pill = self.voice.dictate.is_none() && self.state == State::Listen;
        if m.state == "partial" {
            if in_pill && !self.vpill.turn {
                self.vpill.said = m.text;
            }
            return;
        }
        if in_pill && !self.vpill.turn {
            match m.state {
                "awake" => {
                    if matches!(self.vpill.phase, Phase::Done | Phase::Answering) {
                        self.vpill.said.clear();
                        self.vpill.answer.clear();
                    }
                    self.vpill.close_at = None;
                    self.vpill.phase = Phase::Listening;
                }
                "working" => self.vpill.phase = Phase::Working,
                _ => {}
            }
        }
        if self.voice.dictate.is_some() && m.state == "awake" {
            self.voice.armed = true;
        }
        if self.voice.dictate.is_some() && self.voice.armed && matches!(m.state, "idle" | "off" | "error") {
            self.voice.dictate = None; // l'écoute s'est arrêtée sans phrase
        }
        if m.state == "heard" {
            if m.text.is_empty() {
                return;
            }
            if let Some(f) = self.voice.dictate.take() {
                // bouton micro d'un champ : la phrase s'y écrit, à relire avant d'envoyer
                let old = self.fields[f].text();
                let t = if old.trim().is_empty() { m.text } else { format!("{} {}", old.trim_end(), m.text) };
                self.fields[f].set_text(&t);
                self.set_focus(Some(f));
                self.voice.state = "idle";
                return;
            }
            if in_pill {
                self.pill_send(&m.text);
                self.voice.state = "idle";
                return;
            }
            self.fields[ASK].clear();
            self.open_tab(Tab::Chat);
            self.cmds.push(Cmd::Open);
            self.send_text(&m.text);
            return;
        }
        self.voice.state = m.state;
        self.voice.pct = m.pct.unwrap_or(self.voice.pct);
        self.voice.msg = m.msg;
        if m.state == "downloading" {
            self.voice.getting = m.model;
        }
        // Le champ « Demander » montre que l'assistante écoute.
        let hint = match m.state {
            "awake" => "Je t’écoute…",
            "working" => "Je transcris…",
            _ => "Demander à Aeria…",
        };
        self.fields[ASK].set_hint(hint);
        let chat = if self.voice.dictate == Some(MSG) && self.voice.listening() { hint } else { "Écris à Aeria…" };
        self.fields[MSG].set_hint(chat);
    }

    /// Bouton micro du champ `f`.
    pub(super) fn mic(&mut self, f: usize) {
        let v = &mut self.voice;
        if v.listening() {
            v.dictate = None; // déjà à l'écoute : le bouton l'arrête
            return self.cmds.push(Cmd::Voice(VoiceDo::Cancel));
        }
        if v.state == "downloading" {
            return self.say("Le modèle vocal est en cours de téléchargement.");
        }
        v.pending = true;
        v.armed = false;
        v.dictate = Some(f);
        if v.state != "idle" {
            v.state = "loading"; // micro fermé : il faut le temps de charger le modèle
        }
        self.cmds.push(Cmd::Voice(VoiceDo::Listen));
    }

    /// `.mic-btn` : allumé pendant l'écoute, estompé le temps de charger le modèle.
    pub(super) fn mic_button(&mut self, cv: &mut Canvas, f: usize, r: &Rect, size: f32) {
        let act = Act::Mic(f);
        let (h, p) = (self.hover(&act), self.press(&act));
        let on = self.voice.listening();
        let busy = self.voice.pending && self.voice.state == "loading";
        self.button(cv, act, r);
        cv.save();
        cv.scale_at(p, p, r.cx(), r.cy());
        let rad = r.w / 2.0;
        let k = self.on(key("mic-on", f), on, 200.0, Ease::Css);
        let t = &self.t;
        let mut c = t.fg.mix(h, t.fg3);
        if k > 0.003 {
            cv.fill(&r.inset(-3.0), rad + 3.0, t.accent.fade(0.22 * k));
            cv.fill(r, rad, linear(*r, 135.0, t.accent.fade(k), t.accent2.fade(k)));
            c = Color::WHITE.mix(k, c);
        }
        if k < 0.997 {
            cv.fill(r, rad, t.hover.fade(h * (1.0 - k)));
        }
        if busy {
            c = c.fade(0.55);
        }
        cv.icon("mic", &Rect::centered(r.cx(), r.cy(), size, size), c, 2.0, false);
        cv.restore();
    }

    // -------------------------------------------------------------- page « Voix »

    pub(super) fn voice_page(&mut self, cv: &mut Canvas, r: &Rect) -> f32 {
        let s = self.m.settings.clone();
        let from = r.y;
        let mut r = *r;
        let claude = s.voice_write_by == "claude";
        let note = if claude {
            "Dans n’importe quelle appli : « dis à Paul que j’aurai du retard » écrit au curseur, « plus court et sans \
             fautes » remplace le texte sélectionné. Groq transcrit ta voix (clé du mode Gratuit nécessaire), puis Claude \
             Code rédige avec Haiku : chaque texte compte dans ton abonnement."
        } else {
            "Dans n’importe quelle appli : « dis à Paul que j’aurai du retard » écrit au curseur, « plus court et \
             sans fautes » remplace le texte sélectionné. La clé Groq du mode Gratuit (Réglages › Aeria) est nécessaire : \
             ta voix et le texte sélectionné partent chez Groq, seulement quand tu tiens la touche."
        };
        let mut note = note.to_string();
        if crate::write::limited() {
            note += " Sous Wayland, seulement dans les applis X11 : ouvre une session X11 pour écrire partout.";
        }
        let l = cv.layout(&note, &HINT.line(15.4), r.w - 31.6, true);
        let h = 211.4 + l.as_ref().map_or(0.0, |l| l.h) + 17.8;
        let c = self.section(cv, Rect::new(r.x, r.y, r.w, h), "Dis-le, c’est écrit");
        self.switch(cv, "voiceWrite", "Écrire à la voix", &format!("maintiens {}, parle, relâche", crate::write::key_name(s.voice_write_key)), s.voice_write, &c, r.y + 35.4);
        cv.text("Touche à maintenir", &LABEL, c.x, r.y + 82.4, c.w, self.t.fg2);
        let at = crate::write::KEYS.iter().position(|k| k.0 == s.voice_write_key).unwrap_or(0);
        let items = crate::write::KEYS.iter().map(|k| (k.1, Act::Set("voiceWriteKey", k.0))).collect();
        self.seg(cv, &Rect::new(c.x, r.y + 106.8, c.w, 35.6), at, items);
        cv.text("Qui rédige le texte", &LABEL, c.x, r.y + 149.4, c.w, self.t.fg2);
        let items = vec![("Groq", Act::Set("voiceWriteBy", "groq")), ("Claude Code (Haiku)", Act::Set("voiceWriteBy", "claude"))];
        self.seg(cv, &Rect::new(c.x, r.y + 173.8, c.w, 35.6), claude as usize, items);
        if let Some(l) = l {
            cv.draw(&l, c.x, r.y + 211.4, self.t.fg3);
        }
        r.y += h + 10.0;
        // Réveil à la voix
        let win = s.voice_engine == "groq";
        let note = if win {
            "Windows écoute le micro en continu pour repérer « Aeria », sur ce PC et sans réseau. Seule la phrase \
             qui suit est envoyée à Groq pour être transcrite."
        } else {
            "Le micro est écouté en continu, mais tout reste sur ce PC : le son n’est ni enregistré ni envoyé, \
             seules les phrases sont transcrites en mémoire par un modèle local."
        };
        let nl = cv.layout(note, &HINT.line(15.4), r.w - 31.6, true);
        let nh = nl.as_ref().map_or(0.0, |l| l.h);
        let h1 = 35.4 + 40.0 + 2.0 + nh + 17.8;
        let c = self.section(cv, Rect::new(r.x, r.y, r.w, h1), "Réveil à la voix");
        let hint = "dis « Aeria » : le dock s’ouvre et la phrase suivante lui est envoyée";
        self.voice_switch(cv, &c, r.y + 35.4, s.voice_wake, hint);
        if let Some(l) = nl {
            cv.draw(&l, c.x, r.y + 77.4, self.t.fg3);
        }

        // Reconnaissance
        let mut top = r.y + h1 + 10.0;
        if cfg!(windows) {
            let engine = ENGINES.iter().position(|e| e.0 == s.voice_engine).unwrap_or(0);
            let el = cv.layout(ENGINES[engine].2, &HINT.line(15.4), r.w - 31.6, true);
            let eh = el.as_ref().map_or(0.0, |l| l.h);
            // Windows : pas de modèle, l'état de l'écoute vient sous le choix
            let h = 104.4 + eh + if win { 11.0 + 40.0 + super::settings::FOOT } else { 17.8 };
            let c = self.section(cv, Rect::new(r.x, top, r.w, h), "Moteur");
            cv.text("Qui reconnaît la voix", &LABEL, c.x, top + 42.4, c.w, self.t.fg2);
            let items = ENGINES.iter().map(|e| (e.1, Act::Set("voiceEngine", e.0))).collect();
            self.seg(cv, &Rect::new(c.x, top + 66.8, c.w, 35.6), engine, items);
            if let Some(l) = el {
                cv.draw(&l, c.x, top + 104.4, self.t.fg3);
            }
            if win {
                let y = top + 104.4 + eh + 11.0;
                cv.rule(c.x, y, c.w, self.t.stroke);
                let v = &self.voice;
                let status = match v.state {
                    "loading" => "Préparation de l’écoute…".to_string(),
                    "idle" => "À l’écoute : dis « Aeria », puis ta phrase.".into(),
                    "awake" => "Je t’écoute…".into(),
                    "working" => "Je transcris…".into(),
                    "error" if !v.msg.is_empty() => v.msg.clone(),
                    "error" => "Erreur de l’écoute.".into(),
                    _ if s.voice_wake => "Désactivé.".into(),
                    _ => "Prêt : active l’interrupteur, ou utilise le bouton micro.".into(),
                };
                let color = if v.state == "error" { RED } else { self.t.fg3 };
                cv.text(&status, &HINT, c.x, y + 20.4 - HINT.line / 2.0, c.w, color);
                return top + h - from;
            }
            top += h + 10.0;
        }
        let model = MODELS.iter().position(|m| m.0 == s.voice_model).unwrap_or(1);
        let (id, label, mb, about) = MODELS[model];
        let info = format!("{label} · {mb} Mo — {about}");
        let il = cv.layout(&info, &HINT.line(15.4), r.w - 31.6, true);
        let ih = il.as_ref().map_or(0.0, |l| l.h);
        let v = &self.voice;
        let have = v.models.contains(&id);
        let getting = v.state == "downloading";
        let h2 = 104.4 + ih + 11.0 + 40.0 + if getting { 8.0 } else { 0.0 } + super::settings::FOOT;
        let c = self.section(cv, Rect::new(r.x, top, r.w, h2), "Reconnaissance");
        cv.text("Modèle de reconnaissance", &LABEL, c.x, top + 42.4, c.w, self.t.fg2);
        let items = MODELS.iter().map(|m| (m.1, Act::Set("voiceModel", m.0))).collect();
        self.seg(cv, &Rect::new(c.x, top + 66.8, c.w, 35.6), model, items);
        if let Some(l) = il {
            cv.draw(&l, c.x, top + 104.4, self.t.fg3);
        }
        let mut y = top + 104.4 + ih + 11.0;
        cv.rule(c.x, y, c.w, self.t.stroke);

        // État et boutons
        let v = &self.voice;
        let on = s.voice_wake;
        let status = if getting {
            let name = MODELS.iter().find(|m| m.0 == v.getting).map_or("du modèle", |m| m.1);
            format!("Téléchargement de {name}… {} %", v.pct)
        } else if !have {
            format!("Modèle non téléchargé ({mb} Mo).")
        } else if on {
            match v.state {
                "downloading" | "loading" => "Chargement du modèle…".into(),
                "idle" => "À l’écoute : dis « Aeria ».".into(),
                "awake" => "Je t’écoute…".into(),
                "working" => "Je transcris…".into(),
                "error" if !v.msg.is_empty() => v.msg.clone(),
                "error" => "Erreur du micro.".into(),
                _ => "Désactivé.".into(),
            }
        } else {
            "Téléchargé. Active l’interrupteur pour l’utiliser.".into()
        };
        let red = on && have && v.state == "error";
        let confirm = self.now < v.confirm;
        let (pct, until) = (v.pct, v.confirm);
        let st = text(13.0, 400);
        let mut bx = c.right();
        if !getting {
            let (label, act) = if have {
                (if confirm { "Confirmer ?".to_string() } else { "Supprimer".to_string() }, Act::VoiceDelete)
            } else {
                (format!("Télécharger ({mb} Mo)"), Act::VoiceDownload)
            };
            let w = cv.width(&label, &st) + 22.0;
            bx -= w;
            let b = Rect::new(bx, y + 5.4, w, 30.0);
            self.ghost_label(cv, act, &label, &b, &st);
            bx -= 8.0;
        }
        let color = if red { RED } else { self.t.fg3 };
        cv.text(&status, &HINT, c.x, y + 20.4 - HINT.line / 2.0, bx - c.x - 4.0, color);
        y += 40.0;
        if getting {
            let bar = Rect::new(c.x, y, c.w, 4.0);
            cv.fill(&bar, 2.0, self.t.field);
            let w = self.tr(key("voice-fill", 0), c.w * pct as f32 / 100.0, 300.0, Ease::Smooth);
            if w > 0.5 {
                let f = Rect { w, ..bar };
                cv.fill(&f, 2.0, linear(f, 90.0, self.t.accent, self.t.accent2));
            }
        }
        if confirm {
            self.soon(until - self.now);
        }
        top + h2 - from
    }

    fn voice_switch(&mut self, cv: &mut Canvas, c: &Rect, y: f32, on: bool, hint: &str) {
        let act = Act::Switch("voiceWake");
        self.button(cv, act.clone(), &Rect::new(c.x, y, c.w, 40.0));
        let row = text(12.5, 400);
        let mid = y + 20.4;
        let label = "Réveiller Aeria à la voix";
        let w = cv.width(label, &row);
        let room = c.w - 50.0;
        let fits = w + 3.4 + cv.width(hint, &HINT) <= room;
        let top = if fits { mid - row.line / 2.0 } else { mid - 17.0 };
        cv.text(label, &row, c.x, top, c.w, self.t.fg);
        if fits {
            cv.text(hint, &HINT, c.x + w + 3.4, top + 1.6, room, self.t.fg3);
        } else {
            cv.text(hint, &HINT, c.x, top + row.line, room, self.t.fg3);
        }
        self.toggle(cv, &act, &Rect::new(c.right() - 40.0, y + 8.4, 40.0, 24.0), on);
    }

    /// `.ghost` avec un libellé seul.
    fn ghost_label(&mut self, cv: &mut Canvas, act: Act, label: &str, r: &Rect, st: &Style) {
        let (h, p) = (self.hover(&act), self.press(&act));
        self.button(cv, act, r);
        cv.save();
        cv.scale_at(p, p, r.cx(), r.cy());
        let t = &self.t;
        cv.fill(r, 10.0, t.hover.mix(h, t.glass_b));
        cv.border(r, 10.0, 1.0, t.stroke_hi.mix(h, t.stroke));
        cv.text_in(label, st, r, t.fg.mix(h, t.fg2));
        cv.restore();
    }

    pub(super) fn voice_click(&mut self, a: Act) {
        let model = self.m.settings.voice_model;
        match a {
            Act::VoiceDownload => {
                self.voice.state = "downloading";
                self.voice.pct = 0;
                self.voice.getting = model;
                self.cmds.push(Cmd::Voice(VoiceDo::Download(model)));
            }
            Act::VoiceDelete => {
                if self.now >= self.voice.confirm {
                    self.voice.confirm = self.now + 3000.0;
                    return;
                }
                self.voice.confirm = 0.0;
                self.cmds.push(Cmd::Voice(VoiceDo::Delete(model)));
            }
            Act::PillClose => self.pill_close(),
            _ => {}
        }
    }

    // -------------------------------------------------------------- pilule

    /// Le dock entre dans l'état `Listen` : une pilule neuve.
    pub fn pill_reset(&mut self) {
        self.vpill = Pill { size: (PILL_W.0, MINI_H), ..Pill::default() };
    }

    /// Captures : une réponse déjà là.
    #[cfg(feature = "shot")]
    pub fn pill_demo(&mut self, said: &str, answer: &str) {
        let p = &mut self.vpill;
        p.said = said.into();
        p.answer = answer.into();
        p.phase = Phase::Done;
    }

    /// Le dock quitte l'état `Listen` : la réponse continue dans la conversation.
    pub(super) fn pill_left(&mut self) {
        let p = &mut self.vpill;
        p.close_at = None;
        p.turn = false;
        p.hover = false;
        p.closed = false;
        if matches!(p.phase, Phase::Done | Phase::Answering | Phase::Thinking) {
            p.said.clear();
            p.answer.clear();
            p.phase = Phase::Listening;
        }
    }

    /// Faut-il ranger la pilule ? (`listening` : l'encoche est voulue ; `grace` : sa fermeture est passée)
    pub fn pill_over(&mut self, now: f64, grace: bool) -> bool {
        if let Some(t) = self.vpill.close_at {
            if now >= t {
                self.pill_close();
            }
        }
        let keep = self.vpill.turn || self.vpill.phase == Phase::Done;
        self.vpill.closed || (grace && !keep)
    }

    fn pill_close(&mut self) {
        self.vpill.close_at = None;
        self.vpill.turn = false;
        self.vpill.closed = true;
    }

    fn pill_schedule(&mut self, ms: f64) {
        self.vpill.close_at = if self.vpill.hover { None } else { Some(self.now + ms) };
        if !self.vpill.hover {
            self.soon(ms);
        }
    }

    fn pill_send(&mut self, text: &str) {
        let p = &mut self.vpill;
        p.close_at = None;
        p.said = text.into();
        p.answer.clear();
        p.phase = Phase::Thinking;
        p.turn = true;
        if self.chat.busy() {
            return self.pill_fail("Aeria est encore en train de répondre.");
        }
        self.send_text(text);
        if !self.chat.busy() {
            self.pill_fail("Je n’ai pas pu envoyer : ouvre le dock pour voir pourquoi."); // pas de clé, Claude Code absent…
        }
    }

    fn pill_fail(&mut self, message: &str) {
        let p = &mut self.vpill;
        p.answer = message.into();
        p.phase = Phase::Done;
        p.turn = false;
        self.pill_schedule(6000.0);
    }

    /// Suit la réponse en cours (à chaque image).
    fn pill_follow(&mut self) {
        if !self.vpill.turn {
            return;
        }
        let text = self.chat.answer_text();
        let busy = self.chat.busy();
        if !text.is_empty() && self.vpill.phase != Phase::Answering && busy {
            self.vpill.phase = Phase::Answering;
        }
        self.vpill.answer = text.clone();
        if !busy {
            if text.is_empty() {
                return self.pill_fail("Je n’ai pas pu répondre : ouvre le dock pour voir pourquoi.");
            }
            self.vpill.phase = Phase::Done;
            self.vpill.turn = false;
            let ms = (4000.0 + text.chars().count() as f64 * 45.0).clamp(6000.0, 25000.0);
            self.pill_schedule(ms);
        }
    }

    /// `.listen` : en-tête (micro ou étincelles, texte), phrase entendue, réponse.
    pub(super) fn listen_pill(&mut self, cv: &mut Canvas) {
        let on = self.state == State::Listen;
        let op = self.on(key("listen", 0), on, 300.0, Ease::Smooth);
        if on {
            self.pill_follow();
        }
        if op <= 0.003 || self.state.open() {
            return;
        }
        let keep = self.hits.len();
        let (sw, sh) = self.shell(State::Listen);
        let r = Rect::new((self.full_w() - sw) / 2.0, INSET, sw, sh);
        let g = self.fx(cv, &r, op, 1.0, 0.0, 0.0);
        cv.clip(&r);
        let p = &self.vpill;
        let has_text = !p.said.is_empty() || !p.answer.is_empty();
        let is_answer = matches!(p.phase, Phase::Thinking | Phase::Answering | Phase::Done);
        let head = match p.phase {
            Phase::Listening => "Je t’écoute…",
            Phase::Working => "Je transcris…",
            Phase::Thinking => "Aeria réfléchit…",
            _ => "Aeria",
        };
        let width = if has_text { PILL_W.1 } else { PILL_W.0 };
        let width = width.clamp(PILL_W.0, PILL_W.0.max(520f32.min(self.m.settings.width)));
        self.button(cv, Act::Open(Tab::Chat), &r);

        // En-tête
        let st = display(13.5, 650, 13.5);
        let tw = cv.width(head, &st);
        let hy = r.y + 8.0;
        let x0 = if has_text { r.x + 14.0 } else { r.cx() - (24.0 + 10.0 + tw) / 2.0 };
        let mic = Rect::new(x0, hy, 24.0, 24.0);
        let since = self.mark(key("listen-in", 0));
        let k = if since > 0.0 { Ease::Spring.at(self.anim(since, 0.0, 500.0)) } else { 1.0 };
        cv.save();
        cv.scale_at(k, k, mic.cx(), mic.cy());
        let a = self.t.accent;
        cv.shadow(&mic, 12.0, &[shadow(0.0, 14.0, -2.0, a)]);
        cv.fill(&mic.inset(-4.0), 16.0, a.fade(0.22));
        cv.fill(&mic, 12.0, linear(mic, 135.0, a, self.t.accent2));
        let icon = if is_answer { "sparkles" } else { "mic" };
        cv.icon(icon, &Rect::centered(mic.cx(), mic.cy(), 13.0, 13.0), Color::WHITE, 2.0, false);
        cv.restore();
        cv.text(head, &st, mic.right() + 10.0, hy + 12.0 - 7.0, width - 80.0, self.t.fg);
        if has_text {
            let x = Rect::new(r.x + width - 14.0 - 22.0, hy + 1.0, 22.0, 22.0);
            let h = self.hover(&Act::PillClose);
            self.button(cv, Act::PillClose, &x);
            cv.fill(&x, 11.0, self.t.hover.fade(h));
            cv.icon("x", &Rect::centered(x.cx(), x.cy(), 13.0, 13.0), self.t.fg.mix(h, self.t.fg3), 2.0, false);
        }
        let mut y = hy + 24.0;
        let inner = width - 28.0;

        // Phrase entendue (3 lignes au plus)
        let p = &self.vpill;
        if !p.said.is_empty() {
            let (size, c) = if is_answer { (12.5, self.t.fg3) } else { (13.5, self.t.fg2) };
            let st = text(size, 500).line(size * 1.4);
            if let Some(l) = cv.layout(&p.said, &st, inner, true) {
                y += 8.0;
                let h = l.h.min(st.line * 3.0);
                cv.clip(&Rect::new(r.x + 14.0, y, inner, h));
                cv.draw(&l, r.x + 14.0, y, c);
                cv.pop();
                y += h;
            }
        }
        // Réponse : on garde la fin en vue
        if !self.vpill.answer.is_empty() {
            y += 8.0;
            let answer = self.vpill.answer.clone();
            let live = self.vpill.turn;
            let box_ = Rect::new(r.x + 14.0, y, inner, ANSWER_MAX.min(r.bottom() - y).max(0.0));
            cv.clip(&box_);
            let full = self.md(cv, r.x + 14.0, -10000.0, inner, &answer, 13.5, self.t.fg, false);
            let shown = full.min(ANSWER_MAX);
            let top = y - (full - shown);
            cv.pop();
            cv.clip(&Rect::new(r.x + 14.0, y, inner, shown));
            self.md(cv, r.x + 14.0, top, inner, &answer, 13.5, self.t.fg, live);
            cv.pop();
            y += shown;
        }
        let bottom = y + if has_text { 14.0 } else { 8.0 };
        cv.pop();
        self.fx_end(cv, g);
        // Ce qui a été tracé sous la pilule ne capte pas la souris au-delà d'elle.
        let _ = keep;

        let hover = self.is_hover(&Act::Open(Tab::Chat)) || self.is_hover(&Act::PillClose);
        if hover != self.vpill.hover {
            self.vpill.hover = hover;
            if hover {
                self.vpill.close_at = None;
            } else if self.vpill.phase == Phase::Done {
                self.pill_schedule(3000.0);
            }
        }
        if on {
            let want = (width, (bottom - r.y).clamp(MINI_H, PILL_MAX_H).ceil());
            if want != self.vpill.size {
                self.vpill.size = want;
                self.cmds.push(Cmd::Resize);
            }
        }
    }
}
