//! Mini-dock : la pastille qui reste quand le dock est rangé. Elle montre
//! l'alerte en attente (rappel qui a sonné, minuteur terminé) avec ses boutons, sinon le minuteur et une ligne de
//! texte (paroles). Une notification passe devant quelques secondes : ligne de texte, ou carte pour une autre appli.

use super::*;
use crate::appnotifs::{Note, Status};

const RED: Color = Color::hex(0xff5a6e);
const COUNT: Style = text(12.5, 700).line(12.5).tabular();
const PILL_TIME: Style = display(13.5, 600, 13.5).tabular();
const LINE: Style = display(13.5, 650, 16.875).spaced(-0.1).centered();
const NOTE_TITLE: Style = display(13.5, 650, 17.0).spaced(-0.1);
/// Code reçu, à lire d'un coup d'œil.
const CODE: Style = display(20.0, 700, 24.0).tabular();
const NOTE_TEXT: Style = text(12.5, 500).line(16.0);
const ANSWER: Style = text(12.0, 600);
/// Alerte : début du texte, marges d'un bouton, écart entre deux boutons.
const ALERT_X: f32 = 58.0;
const ANSWER_PAD: f32 = 24.0;
const ANSWER_GAP: f32 = 6.0;

/// Notification montrée dans la pastille pendant quelques secondes.
pub(super) struct Notice {
    text: String,
    icon: &'static str,
    /// écran ouvert au clic
    tab: Tab,
    /// notification d'une autre appli
    card: Option<Note>,
    /// le rappel ou le minuteur montré par l'alerte : elle suffit, avec ses boutons
    alert: bool,
    /// temps d'affichage restant (ms) : il ne s'écoule que lorsque la pastille est visible
    left: f64,
    born: f64,
}

/// Rappel sonné ou minuteur terminé qui attend une réponse.
#[derive(Clone, PartialEq, Debug)]
struct Alarm {
    /// id du rappel, ou « timer »
    id: String,
    title: String,
    detail: String,
}

/// Question posée dans la pastille : alerte ou proposition, avec ses boutons.
pub(super) struct Ask {
    /// repère de l'heure d'arrivée, pour l'animation
    pub key: u64,
    pub icon: &'static str,
    /// ami dont la photo remplace l'icône, s'il en a une : `uid`, pseudo
    pub face: Option<(String, String)>,
    pub title: String,
    pub detail: String,
    /// rouge pour une alerte, sinon l'accent
    pub red: bool,
    /// de droite à gauche
    pub buttons: Vec<(&'static str, Act)>,
    /// part du temps restant (trait en bas), si la question s'efface seule
    pub left: Option<f32>,
    /// niveau du micro (0 à 1) : des barres à la place de l'icône
    pub level: Option<f32>,
    /// titre en grand, sous le détail (code à lire)
    pub big: bool,
}

/// Ligne affichée : texte, silence, icône d'une notification.
#[derive(Clone, PartialEq)]
struct Shown {
    text: String,
    gap: bool,
    icon: Option<&'static str>,
    /// paroles mot par mot : instant et place de chacun
    words: Vec<(i64, usize)>,
}

/// Ce que montrait la dernière image, pour animer les changements.
#[derive(Default)]
pub(super) struct Pill {
    line: Option<(Shown, f64)>,
    old: Option<(Shown, f64)>,
    /// heure de la dernière image, si la pastille était visible
    seen: Option<f64>,
}

/// Coupe `t` pour qu'il tienne sur `rows` lignes de largeur `w`.
fn clamp_lines(cv: &mut Canvas, t: &str, st: &Style, w: f32, rows: f32) -> String {
    let mut s = t.to_string();
    while cv.layout(&s, st, w, true).is_some_and(|l| l.h > rows * st.line + 0.5) {
        let cut = s.trim_end_matches('…').trim_end();
        let n = cut.chars().count();
        if n <= 1 {
            break;
        }
        s = cut.chars().take(n - (n / 20).max(1)).collect::<String>().trim_end().to_string() + "…";
    }
    s
}

impl Ui {
    // -------------------------------------------------------------- notifications

    /// Montre `text` dans la pastille. Dock ouvert, l'information est déjà visible.
    pub(super) fn notice(&mut self, text: String, icon: &'static str, tab: Tab, card: Option<Note>) {
        if text.is_empty() || self.state.open() {
            return;
        }
        self.drop_offer();
        let left = (4500.0 + text.chars().count() as f64 * 45.0).clamp(5000.0, 10_000.0);
        self.notice = Some(Notice { text, icon, tab, card, alert: false, left, born: self.now });
        self.cmds.push(Cmd::Mini);
        self.next = self.now;
    }

    pub fn drop_notice(&mut self) {
        if self.notice.take().is_some() {
            self.cmds.push(Cmd::Mini);
        }
    }
    /// Une notification attend : la pastille se montre même devant une appli en plein écran.
    pub fn has_notice(&self) -> bool {
        self.notice.is_some() || self.writing() || self.code_new() || self.friend_new() || self.low_new()
    }

    /// Rappel ou minuteur qui vient de sonner.
    pub(super) fn ring_notice(&mut self) {
        let Some(a) = self.m.alerts.last().cloned() else { return };
        // Un rappel répété n'attend pas de réponse (déjà reporté à la prochaine fois) : il passe en ligne de texte.
        let waits = a.id == "timer" || self.m.pending().iter().any(|&i| self.m.reminders[i].s("id") == a.id);
        let front = self.waiting().is_some_and(|w| (w.id == "timer") == (a.id == "timer"));
        if a.id == "timer" {
            self.notice(a.text, "timer", Tab::Timer, None);
        } else {
            self.notice(format!("Rappel · {}", a.text), "clock", Tab::Reminders, None);
        }
        if let Some(n) = &mut self.notice {
            n.alert = waits && front;
        }
    }

    /// Alerte sans réponse : minuteur terminé, sinon le dernier rappel qui a sonné.
    fn waiting(&self) -> Option<Alarm> {
        let mut a = if self.m.timer.state() == TimerState::Ringing {
            Alarm { id: "timer".into(), title: "Minuteur terminé".into(), detail: crate::model::fmt_duration(self.m.timer.duration) }
        } else {
            let r = &self.m.reminders[*self.m.pending().first()?];
            let (due, now) = (r.i("due"), crate::clock::now_ms());
            let today = crate::clock::day_number(&crate::clock::local(due)) == crate::clock::day_number(&crate::clock::local(now));
            let when = if today { crate::clock::fmt_time(due) } else { crate::clock::fmt_when(due, now) };
            Alarm { id: r.s("id").into(), title: r.s("text").into(), detail: format!("Rappel · {when}") }
        };
        match self.m.alert_count() {
            0 | 1 => {}
            2 => a.detail += " · + 1 autre",
            n => a.detail += &format!(" · + {} autres", n - 1),
        }
        Some(a)
    }

    /// L'alerte à dessiner, si aucune autre notification ne passe devant. Selon le réglage, elle reste jusqu'à la
    /// réponse ou seulement le temps d'une notification.
    fn alarm(&self) -> Option<Alarm> {
        let shown = self.notice.as_ref().map_or(self.m.settings.alert_stay, |n| n.alert);
        if shown { self.waiting() } else { None }
    }

    pub(super) fn alarm_shown(&self) -> bool {
        self.alarm().is_some()
    }

    /// Le mini-dock montre une alerte ou une proposition avec ses boutons.
    pub fn pill_has_buttons(&self) -> bool {
        self.alarm_shown() || self.code_shown() || self.low_shown() || self.has_offer() || self.writing() || self.friend_shown()
    }

    /// Ce qui s'écrit dans une autre appli ou un code reçu : rien ne passe devant.
    fn pill_busy(&self) -> bool {
        self.writing() || self.code_shown()
    }
    /// Téléphone dont la notification est affichée.
    pub(super) fn notice_phone(&self) -> Option<&str> {
        self.notice.as_ref()?.card.as_ref().map(|c| c.phone.as_str()).filter(|p| !p.is_empty())
    }

    /// Ce qui s'écrit dans une autre appli, sinon un code reçu, sinon un ami qui toque (il attend), sinon l'alerte, sinon le téléphone
    /// presque vide, sinon une proposition ; une notification passe devant ces quatre derniers.
    fn pill_question(&self) -> Option<Ask> {
        if self.writing() {
            return self.write_ask();
        }
        if self.code_shown() {
            return self.code_ask();
        }
        if self.friend_shown() {
            return self.friend_ask();
        }
        let Some(a) = self.alarm() else {
            return if self.notice.is_none() { self.low_ask().or_else(|| self.offer_ask()) } else { None };
        };
        let acts = [Act::PillDone(a.id.clone()), Act::PillSnooze(a.id.clone())];
        Some(Ask {
            key: key("alarm-in", &a.id),
            face: None,
            icon: if a.id == "timer" { "timer" } else { "bell" },
            buttons: answers(&a.id).into_iter().zip(acts).collect(),
            title: a.title,
            detail: a.detail,
            red: true,
            left: None,
            level: None,
            big: false,
        })
    }

    /// Réponse à l'alerte du mini-dock.
    pub(super) fn answer_pill(&mut self, id: &str, done: bool) {
        self.answer_alert(id, done);
        if self.notice.as_ref().is_some_and(|n| n.alert) {
            self.drop_notice();
        }
    }

    /// Notification d'une autre appli.
    pub fn got_note(&mut self, n: Note, now: f64) {
        self.now = now;
        if !self.m.settings.app_notifs {
            return; // coupé entre-temps
        }
        self.show_note(n, self.m.settings.app_notifs_text);
    }

    /// `full` : avec son contenu, sinon seulement le nom de l'appli.
    pub(super) fn show_note(&mut self, mut n: Note, full: bool) {
        let now = self.now;
        n.app = n.app.trim().to_string();
        if n.app.is_empty() {
            n.app = "Application".into();
        }
        if !full {
            (n.title, n.text) = (n.app.clone(), "Nouvelle notification".into());
        }
        let line = [&n.title, &n.text].into_iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" — ");
        if line.is_empty() {
            return;
        }
        if self.state.open() {
            self.say(&format!("{} · {line}", n.app));
            self.next = now;
        } else {
            if n.title.is_empty() {
                n.title = std::mem::take(&mut n.text);
            }
            self.notice(line, "bell", Tab::Today, Some(n));
        }
    }

    /// Réponse de Windows quand on demande à lire les notifications.
    pub fn got_status(&mut self, s: Status, now: f64) {
        self.now = now;
        self.notifs = Some(s);
        if s != Status::Allowed && self.m.settings.app_notifs {
            self.say(status_text(s));
            self.m.set("appNotifs", false);
            self.cmds.push(Cmd::Notifs(false));
        }
        self.next = now;
    }

    /// Décompte la notification affichée ; une minute au plus si la pastille ne peut pas se montrer.
    pub(super) fn run_notice(&mut self) {
        let last = std::mem::replace(&mut self.pill.seen, (self.state == State::Mini).then_some(self.now));
        let Some(n) = &mut self.notice else { return };
        if self.write.is_some() || self.phone_notes.busy() {
            n.born = self.now; // cachée derrière ce qui s'écrit ou un code : elle se montrera après
            return;
        }
        if let (Some(last), State::Mini) = (last, self.state) {
            n.left -= self.now - last;
        }
        let left = n.left;
        if left <= 0.0 || self.now - n.born > 60_000.0 {
            self.drop_notice();
        } else if self.state == State::Mini {
            self.soon(left + 1.0);
        }
    }

    /// Clic sur la pastille.
    pub(super) fn pill_click(&mut self) {
        if self.writing() {
            return self.write_dismiss();
        }
        if self.code_shown() {
            return self.code_copy();
        }
        if self.friend_shown() {
            return self.friend_click();
        }
        if let Some(a) = self.alarm() {
            return self.open_tab(if a.id == "timer" { Tab::Timer } else { Tab::Reminders });
        }
        if self.has_offer() {
            return self.ignore_offer(); // à côté des boutons : non merci
        }
        if let Some(id) = self.notice_phone().map(String::from) {
            self.drop_notice(); // vue ici : elle disparaît aussi du téléphone
            return self.phone_close(id);
        }
        let app = self.notice.as_ref().and_then(|n| n.card.as_ref()).map(|c| c.aumid.clone()).filter(|a| !a.is_empty());
        if let Some(app) = app {
            self.drop_notice();
            return self.cmds.push(Cmd::OpenApp(app));
        }
        let shown = self.notice.as_ref().map(|n| n.tab).or(self.lyric().map(|_| Tab::Music));
        let rest = if self.pill_timer().is_none() && self.pill_shelf() > 0 { Tab::Shelf } else { Tab::Timer };
        self.open_tab(self.alert_tab().or(shown).unwrap_or(rest));
    }

    // -------------------------------------------------------------- mesures

    fn pill_timer(&self) -> Option<(String, bool)> {
        let s = self.m.timer.state();
        (self.m.settings.timer_pill && matches!(s, TimerState::Running | TimerState::Paused))
            .then(|| (self.m.timer.card(self.wall).0, s == TimerState::Paused))
    }

    /// Nombre de fichiers en attente sur l'étagère.
    fn pill_shelf(&self) -> usize {
        if crate::shelf::ON { self.m.shelf.len() } else { 0 }
    }

    /// La notification passe devant les paroles.
    fn pill_line(&self) -> Option<Shown> {
        match &self.notice {
            Some(n) => Some(Shown { text: n.text.clone(), gap: false, icon: Some(n.icon), words: vec![] }),
            None => self.lyric().map(|l| {
                let gap = l.text.is_empty();
                Shown { text: if gap { "♪".into() } else { l.text.clone() }, gap, icon: None, words: l.words.clone() }
            }),
        }
    }

    /// Le mini-dock a-t-il quelque chose à montrer ?
    pub fn wants_mini(&self) -> bool {
        self.notice.is_some() || self.pill_busy() || self.friend_shown() || self.low_shown() || self.has_offer() || self.m.alert_count() > 0 || self.pill_timer().is_some() || self.pill_shelf() > 0 || self.lyric().is_some()
    }

    /// Taille du mini-dock.
    pub fn measure_mini(&mut self, cv: &mut Canvas) {
        self.wall = crate::clock::now_ms();
        let front = self.pill_busy();
        if let Some(card) = self.notice.as_mut().filter(|_| !front).and_then(|n| n.card.as_mut()) {
            let title = cv.width(&card.title, &NOTE_TITLE);
            let body = cv.width(&card.text, &NOTE_TEXT) * 1.06; // 6 % de marge pour les retours à la ligne
            let want = title.max(body).clamp(160.0, 300.0);
            let w = (((84.0 + want) / 8.0).ceil() * 8.0).clamp(264.0, 440.0);
            card.text = clamp_lines(cv, &card.text, &NOTE_TEXT, w - 80.0, 2.0);
            let lines = if card.text.is_empty() { 0.0 } else { cv.layout(&card.text, &NOTE_TEXT, w - 80.0, true).map_or(0.0, |l| l.h) };
            (self.mini_w, self.mini_h) = (w, (41.0 + if lines > 0.0 { 2.0 + lines } else { 0.0 }).max(56.0));
            return;
        }
        if let Some(a) = self.pill_question() {
            let answers: f32 = a.buttons.iter().map(|(t, _)| cv.width(t, &ANSWER) + ANSWER_PAD + ANSWER_GAP).sum();
            let text = cv.width(&a.title, if a.big { &CODE } else { &NOTE_TITLE }).max(cv.width(&a.detail, &NOTE_TEXT));
            let w = ALERT_X + text + 14.0 + answers + 12.0;
            (self.mini_w, self.mini_h) = (((w / 8.0).ceil() * 8.0).clamp(if a.buttons.is_empty() { 200.0 } else { 264.0 }, 480.0), 56.0);
            return;
        }
        self.mini_h = MINI_H;
        // Une notification passe devant l'alerte, ou elle ne reste pas (réglage) : il en reste la cloche.
        let n = self.m.alert_count();
        let chip = if n > 0 { 35.0 + cv.width(&n.to_string(), &COUNT) } else { 0.0 };
        // Chiffres mesurés comme des 0 : la largeur ne doit pas bouger à chaque seconde.
        let time = self.pill_timer().map_or(0.0, |(t, _)| {
            let zeros: String = t.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
            28.0 + cv.width(&zeros, &PILL_TIME)
        });
        // Fichiers de l'étagère, après le minuteur.
        let files = match self.pill_shelf() {
            0 => 0.0,
            n => 28.0 + cv.width(&n.to_string(), &PILL_TIME),
        };
        let time = time + files + if time > 0.0 && files > 0.0 { 10.0 } else { 0.0 };
        self.mini_w = if let Some(l) = self.pill_line() {
            let before = if chip > 0.0 { chip + 8.0 } else { 0.0 } + if time > 0.0 { time + 10.0 } else { 0.0 };
            // Par pas de 8 : la fenêtre change moins souvent de taille.
            (((67.0 + before + cv.width(&l.text, &LINE)) / 8.0).ceil() * 8.0).clamp(180.0, 560.0)
        } else if chip + time > 0.0 {
            let gap = if chip > 0.0 && time > 0.0 { 8.0 } else { 0.0 };
            (14.0 + chip + gap + time).ceil().max(40.0)
        } else {
            0.0
        };
    }

    // -------------------------------------------------------------- dessin

    pub(super) fn pill(&mut self, cv: &mut Canvas) {
        let on = self.state == State::Mini;
        let op = self.on(key("pill", 0), on, 300.0, Ease::Smooth);
        if op <= 0.003 || self.state.open() || self.mini_w <= 0.0 {
            return;
        }
        let w = self.tr(key("pill-w", 0), self.mini_w, 100.0, Ease::Smooth);
        let r = Rect::new((self.full_w() - w) / 2.0, INSET, w, self.mini_h);
        if on {
            self.button(cv, Act::Pill, &r);
        }
        let g = self.fx(cv, &r, op, 1.0, 0.0, 0.0);
        if !self.pill_busy() && self.notice.as_ref().is_some_and(|n| n.card.is_some()) {
            self.pill_card(cv, &r);
        } else if let Some(a) = self.pill_question() {
            self.pill_ask(cv, &r, a);
        } else {
            self.pill_row(cv, &r);
        }
        self.fx_end(cv, g);
    }

    /// Alerte ou proposition : icône, texte et détail, boutons de réponse.
    fn pill_ask(&mut self, cv: &mut Canvas, r: &Rect, a: Ask) {
        let k = a.key;
        if !self.marks.contains_key(&k) {
            self.marks.insert(k, self.now);
        }
        let p = Ease::Smooth.at(self.anim(self.mark(k), 0.0, 450.0));
        let g = self.fx(cv, r, p, lerp(0.97, 1.0, p), 0.0, 12.0 * (1.0 - p));
        let c = Rect::new(r.x + 12.0, r.cy() - 17.0, 34.0, 34.0);
        let (c1, c2) = if a.red { (RED, Color::hex(0xff8a5c)) } else { (self.t.accent, self.t.accent2) };
        cv.shadow(&c, 17.0, &[shadow(0.0, 12.0, -2.0, c1)]);
        cv.fill(&c, 17.0, linear(c, 135.0, c1, c2));
        cv.shadow(&c, 17.0, &[inset(1.0, 0.0, Color::WHITE.fade(0.35))]);
        let icon = Rect::centered(c.cx(), c.cy(), 18.0, 18.0);
        if let Some(level) = a.level {
            // Barres qui suivent la voix ; un léger mouvement dit que l'écoute tourne.
            for i in 0..5 {
                let wave = if self.m.settings.reduce { 0.5 } else { ((self.now / 130.0 + i as f64 * 1.9).sin() * 0.5 + 0.5) as f32 };
                let h = 4.0 + 14.0 * (0.12 + 0.88 * level) * lerp(0.35, 1.0, wave);
                cv.fill(&Rect::centered(c.cx() + (i as f32 - 2.0) * 4.5, c.cy(), 2.5, h), 1.25, Color::WHITE);
            }
        } else if let Some((uid, who)) = a.face.as_ref().filter(|f| self.m.face(&f.0).is_some()) {
            self.face(cv, uid, who, &c);
        } else if a.red && a.icon == "bell" {
            self.bell(cv, &icon, 2.0, 1100.0, Color::WHITE);
        } else {
            cv.icon(a.icon, &icon, Color::WHITE, 2.0, false);
        }
        let mut x = r.right() - 12.0;
        for (i, (t, act)) in a.buttons.into_iter().enumerate() {
            let w = cv.width(t, &ANSWER) + ANSWER_PAD;
            let b = Rect::new(x - w, r.cy() - 14.0, w, 28.0);
            let (h, p) = (self.hover(&act), self.press(&act));
            self.button(cv, act, &b);
            cv.save();
            cv.scale_at(p, p, b.cx(), b.cy());
            let fg = if i == 0 {
                cv.fill(&b, 14.0, linear(b, 135.0, self.t.accent, self.t.accent2));
                cv.fill(&b, 14.0, Color::WHITE.fade(0.16 * h));
                Color::WHITE
            } else {
                cv.fill(&b, 14.0, self.t.fg.fade(lerp(0.12, 0.22, h)));
                self.t.fg
            };
            cv.text_in(t, &ANSWER, &b, fg);
            cv.restore();
            x = b.x - ANSWER_GAP;
        }
        let left = r.x + ALERT_X;
        let room = (x - 8.0 - left).max(1.0);
        if a.big {
            cv.text(&a.detail, &NOTE_TEXT, left, r.cy() - 21.0, room, self.t.fg2);
            cv.text(&a.title, &CODE, left, r.cy() - 4.0, room, self.t.fg);
        } else {
            cv.text(&a.title, &NOTE_TITLE, left, r.cy() - 17.5, room, self.t.fg);
            cv.text(&a.detail, &NOTE_TEXT, left, r.cy() + 1.5, room, self.t.fg2);
        }
        if let Some(p) = a.left {
            let all = Rect::new(r.x + tokens::SHELL_RADIUS, r.bottom() - 2.0, r.w - 2.0 * tokens::SHELL_RADIUS, 2.0);
            cv.fill(&Rect { w: all.w * p, ..all }, 1.0, linear(all, 90.0, self.t.accent, self.t.accent2));
        }
        self.fx_end(cv, g);
    }

    fn pill_row(&mut self, cv: &mut Canvas, r: &Rect) {
        let mut x = r.x + 7.0;
        let n = self.m.alert_count();
        if n > 0 {
            let t = n.to_string();
            let c = Rect::new(x, r.cy() - 13.0, 35.0 + cv.width(&t, &COUNT), 26.0);
            cv.shadow(&c, 13.0, &[shadow(0.0, 12.0, -2.0, RED)]);
            cv.fill(&c, 13.0, linear(c, 135.0, RED, Color::hex(0xff8a5c)));
            cv.shadow(&c, 13.0, &[inset(1.0, 0.0, Color::WHITE.fade(0.35))]);
            self.bell(cv, &Rect::new(c.x + 8.0, c.cy() - 7.5, 15.0, 15.0), 2.0, 1100.0, Color::WHITE);
            cv.text(&t, &COUNT, c.x + 27.0, c.cy() - 6.25, 60.0, Color::WHITE);
            x = c.right() + 8.0;
        }
        if let Some((t, paused)) = self.pill_timer() {
            let (c, ic) = if paused { (self.t.fg2, self.t.fg2) } else { (self.t.fg, self.t.ink()) };
            cv.icon("timer", &Rect::new(x + 4.0, r.cy() - 7.5, 15.0, 15.0), ic, 2.0, false);
            let w = cv.text(&t, &PILL_TIME, x + 24.0, r.cy() - 6.75, 200.0, c);
            x += 38.0 + w;
        }
        let files = self.pill_shelf();
        if files > 0 {
            cv.icon("inbox", &Rect::new(x + 4.0, r.cy() - 7.5, 15.0, 15.0), self.t.ink(), 2.0, false);
            x += 38.0 + cv.text(&files.to_string(), &PILL_TIME, x + 24.0, r.cy() - 6.75, 60.0, self.t.fg);
        }
        let line = self.pill_line();
        if line.as_ref() != self.pill.line.as_ref().map(|l| &l.0) {
            let old = std::mem::replace(&mut self.pill.line, line.map(|l| (l, self.now)));
            self.pill.old = old.map(|o| (o.0, self.now));
            self.cmds.push(Cmd::Mini);
        }
        let Some((now, since)) = self.pill.line.clone() else { return };

        let art = Rect::new(x, r.cy() - 13.0, 26.0, 26.0);
        cv.shadow(&art, 13.0, &[shadow(0.0, 12.0, -2.0, self.t.tint)]);
        match now.icon {
            Some(icon) => {
                cv.fill(&art, 13.0, linear(art, 135.0, self.t.accent, self.t.accent2));
                cv.icon(icon, &Rect::centered(art.cx(), art.cy(), 15.0, 15.0), Color::WHITE, 2.0, false);
            }
            None => {
                self.cover(cv, &art, 13.0);
            }
        }
        let room = Rect::new(art.right() + 10.0, r.y, r.right() - 16.0 - art.right() - 10.0, r.h);
        // L'ancienne ligne monte et s'efface pendant que la nouvelle arrive.
        if let Some((old, at)) = self.pill.old.clone() {
            let p = Ease::Smooth.at(self.anim(at, 0.0, 350.0));
            if p < 1.0 {
                self.verse(cv, &room, &old, 1.0 - p, lerp(1.0, 0.97, p), -12.0 * p);
            } else {
                self.pill.old = None;
            }
        }
        let p = Ease::Smooth.at(self.anim(since, 0.0, 450.0));
        self.verse(cv, &room, &now, p, lerp(0.97, 1.0, p), 12.0 * (1.0 - p));
        if now.icon.is_none() {
            self.wake_line();
        }
    }

    fn verse(&mut self, cv: &mut Canvas, room: &Rect, s: &Shown, op: f32, scale: f32, dy: f32) {
        let t = clamp_lines(cv, &s.text, &LINE, room.w.max(1.0), 2.0);
        let Some(l) = cv.layout(&t, &LINE, room.w.max(1.0), true) else { return };
        let y = room.cy() - l.h / 2.0;
        let g = self.fx(cv, &Rect::new(room.x, y, room.w, l.h), op, scale, 0.0, dy);
        let lit = Rect::new(room.cx() - l.w / 2.0, y, l.w, l.h);
        self.text_glow(cv, &lit, LINE.line, 16.0, 0.65);
        let (fg, idle) = (self.t.fg, self.t.fg3);
        if s.words.is_empty() {
            cv.draw(&l, room.x, y, if s.gap { idle } else { fg });
        } else {
            self.sung(cv, &l, (room.x, y), t.encode_utf16().count(), &s.words, |k| fg.mix(lerp(0.3, 1.0, k), idle));
        }
        self.fx_end(cv, g);
    }

    fn pill_card(&mut self, cv: &mut Canvas, r: &Rect) {
        let Some((n, born)) = self.notice.as_ref().and_then(|n| Some((n.card.clone()?, n.born))) else { return };
        let k = key("card-in", born.to_bits());
        if !self.marks.contains_key(&k) {
            self.marks.insert(k, self.now);
        }
        let p = Ease::Smooth.at(self.anim(self.mark(k), 0.0, 450.0));
        let g = self.fx(cv, r, p, lerp(0.97, 1.0, p), 0.0, 12.0 * (1.0 - p));
        let logo = Rect::new(r.x + 14.0, r.cy() - 18.0, 36.0, 36.0);
        if let Some(i) = &n.icon {
            cv.fill(&logo, 9.0, self.t.fg.fade(0.1));
            cv.fill(&logo, 9.0, Paint::Image(i.clone(), logo, 1.0));
        } else {
            cv.fill(&logo, 9.0, linear(logo, 135.0, self.t.accent, self.t.accent2));
            let first: String = n.app.chars().next().unwrap_or('?').to_uppercase().collect();
            cv.text_in(&first, &display(16.0, 700, 16.0), &logo, Color::WHITE);
        }
        if !n.phone.is_empty() {
            // Elle vient du téléphone : un petit téléphone au coin de l'icône.
            let b = Rect::centered(logo.right() - 2.0, logo.bottom() - 2.0, 17.0, 17.0);
            cv.fill(&b, 8.5, linear(b, 135.0, self.t.accent, self.t.accent2));
            cv.icon("phone", &Rect::centered(b.cx(), b.cy(), 10.0, 10.0), Color::WHITE, 2.4, false);
        }
        let (x, w) = (logo.right() + 12.0, r.w - 80.0);
        let body = if n.text.is_empty() { None } else { cv.layout(&n.text, &NOTE_TEXT, w, true) };
        let h = 17.0 + body.as_ref().map_or(0.0, |l| 2.0 + l.h);
        let y = r.cy() - h / 2.0;
        cv.text(&n.title, &NOTE_TITLE, x, y, w, self.t.fg);
        if let Some(l) = body {
            cv.draw(&l, x, y + 19.0, self.t.fg2);
        }
        self.fx_end(cv, g);
    }
}

/// Réponses proposées, de droite à gauche.
fn answers(id: &str) -> [&'static str; 2] {
    if id == "timer" { ["OK", "+1 min"] } else { ["Fait", "+10 min"] }
}

pub(super) fn status_text(s: Status) -> &'static str {
    match s {
        Status::Allowed => "Actif : les notifications des autres applis s'affichent dans la pastille.",
        Status::Denied => "Windows refuse l'accès. Autorise-le dans Paramètres › Confidentialité et sécurité › Notifications.",
        Status::Unsupported => "Pas encore pris en charge sur ce système.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::{Px, Surface};
    use crate::store::Store;
    use serde_json::json;

    struct Bench {
        ui: Ui,
        cv: Canvas,
        s: Surface,
        now: f64,
    }

    impl Bench {
        fn draw(&mut self) {
            for _ in 0..8 {
                self.now += 200.0;
                self.ui.measure_mini(&mut self.cv);
                self.cv.begin(&self.s, &Px { left: 0, top: 0, right: 1000, bottom: 300 }).unwrap();
                self.ui.draw(&mut self.cv, 0.0, 0.0, self.now);
                self.cv.end().unwrap();
            }
        }
        /// Vrai clic : position de la souris, appui, relâchement.
        fn click(&mut self, a: Act) {
            self.draw();
            let r = self.ui.hits.iter().find(|h| h.act == a).unwrap_or_else(|| panic!("{a:?} absent")).rect;
            self.ui.mouse_move(r.cx(), r.cy());
            self.ui.mouse_down(false);
            self.ui.mouse_up();
        }
        fn title(&self) -> Option<String> {
            self.ui.alarm().map(|a| a.title)
        }
    }

    #[test]
    fn alerte_reste_et_se_traite_dans_la_pastille() {
        let dir = std::env::temp_dir().join(format!("aeria-alerte-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ui = Ui::new(Model::load(Store::at(dir.clone())));
        let mut b = Bench { ui, cv: Canvas::new(1.0).unwrap(), s: Surface::new(1000, 300).unwrap(), now: 1e5 };
        let wall = crate::clock::now_ms();
        let rem = |id: &str, text: &str, due: i64, repeat: &str| {
            json!({"id": id, "text": text, "due": due, "repeat": repeat, "firedAt": null, "done": false}).as_object().unwrap().clone()
        };
        b.ui.set_state(State::Mini, b.now);
        assert!(!b.ui.pill_has_buttons());

        b.ui.m.reminders = vec![rem("a", "Appeler Camille", wall - 5, "none")];
        assert!(b.ui.tick(b.now));
        assert_eq!(b.title().as_deref(), Some("Appeler Camille"));
        // La notification finie, l'alerte reste.
        b.draw();
        b.ui.drop_notice();
        b.draw();
        assert_eq!(b.title().as_deref(), Some("Appeler Camille"));
        assert_eq!(b.ui.mini_h, 56.0);

        // Réglage coupé : quelques secondes avec ses boutons, puis la cloche.
        b.ui.m.set("alertStay", false);
        assert!(b.title().is_none() && b.ui.wants_mini());
        b.ui.ring_notice();
        assert!(b.ui.pill_has_buttons());
        b.ui.drop_notice();
        b.ui.m.set("alertStay", true);

        // Une autre notification passe devant, puis l'alerte revient.
        b.ui.notice("Mode démarré".into(), "bell", Tab::Today, None);
        assert!(b.title().is_none());
        b.ui.drop_notice();

        b.click(Act::PillSnooze("a".into()));
        assert!(b.title().is_none() && !b.ui.wants_mini());
        assert_eq!(b.ui.m.upcoming().len(), 1);

        // Deux alertes : « Fait » passe à la suivante.
        b.ui.m.reminders = vec![rem("b", "Sortir le plat", wall - 5, "none")];
        b.ui.tick(b.now);
        b.ui.m.timer_countdown(1000);
        b.ui.m.check(wall + 60_000);
        assert_eq!(b.title().as_deref(), Some("Minuteur terminé"));
        assert!(b.ui.alarm().unwrap().detail.ends_with("+ 1 autre"));
        b.click(Act::PillDone("timer".into()));
        assert_eq!(b.title().as_deref(), Some("Sortir le plat"));
        b.click(Act::PillDone("b".into()));
        assert!(b.title().is_none() && b.ui.m.pending().is_empty());
        assert_eq!(b.ui.state, State::Mini, "répondre n'ouvre pas le dock");

        // Un rappel répété passe en ligne de texte, sans rester.
        b.ui.m.reminders = vec![rem("c", "Boire", wall - 5, "daily")];
        b.ui.tick(b.now);
        assert!(b.ui.has_notice() && !b.ui.pill_has_buttons());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
