//! Page « Modes » des Réglages (liste, puis page d'un mode), pilule du mode en cours dans la barre, démarrage par
//! l'ouverture d'une appli. Le modèle est dans `modes.rs`.
//!
//! La page d'un mode ne montre que ce qui est réglé, une phrase par ligne ; un clic déplie la ligne à modifier.
//! Ses champs de texte (nom, appli, valeur d'une action) partagent un seul `Field` : celui qu'on clique le reçoit,
//! les autres s'affichent en texte simple.

use super::settings::FOOT;
use super::*;
use crate::model::ACCENTS;
use crate::modes::{app_file, app_id, app_name, default_value, runs_things, step_line, step_text, summary, MUSIC, MUTE, STEPS};
use serde_json::{json, Map, Value};

/// Ce qu'on fait à un mode.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Md {
    /// page du mode, retour à la liste
    Open,
    Back,
    Run,
    Del,
    Name,
    /// menu « Choisir une appli », saisie de son nom
    AppAdd,
    AppType,
    App,
    AppOk,
    AppPick,
    AppDel(usize),
    /// menu « Ajouter une action »
    StepAdd,
    SetAdd(&'static str),
    StepDel(usize),
    /// déplie l'action
    StepRow(usize),
    StepPick(usize),
    /// menu « Musique » ou « Son »
    StepChoice(usize),
    SetChoice(usize, &'static str),
    /// champ d'une action (chemin, secondes)
    StepValue(usize),
    /// menu « Ajouter un réglage »
    OnAdd,
    SetOn(&'static str, &'static str),
    OnDel(&'static str),
    AccentRow,
    Accent(usize),
}

/// Réglages imposés pendant le mode : clé, valeur (vide : oui / non), icône, libellé.
const BEHAVIORS: [(&str, &str, &str, &str); 5] = [
    ("silent", "", "bell", "Notifications sans son"),
    ("noTrackCard", "", "music", "Carte musique toujours rangée"),
    ("noLyrics", "", "lyrics", "Pas de paroles, dock rangé"),
    ("voice", "off", "mic", "Réveil par « Aeria » coupé"),
    ("voice", "on", "mic", "Réveil par « Aeria » actif"),
];
const HINT: Style = text(11.0, 400);
const ORANGE: Color = Color::hex(0xffb547);
const PHONE_RUNS: &str = "Ce mode ouvre un programme ou un fichier sur ce PC, et ton téléphone peut le démarrer. \
Si tu perds ton téléphone, retire-le dans Réglages › Compte.";
const SMALL: Style = text(12.0, 400);
const BODY: Style = text(13.0, 400);
const SEC: Style = text(12.5, 600);
const RED: Color = Color::hex(0xff7b8a);
/// Hauteur d'une ligne ; d'un mode dans la liste.
const ROW: f32 = 36.0;
const ITEM: f32 = 52.0;

/// Une ligne de la page d'un mode.
struct Line<'a> {
    icon: &'static str,
    label: &'a str,
    /// reste à remplir
    dim: bool,
    /// clic sur la ligne, et ligne dépliée
    act: Option<Md>,
    open: bool,
    del: Md,
}

fn mode_on<'a>(m: &'a Map<String, Value>, k: &str) -> Option<&'a Value> {
    m.get("on").and_then(|o| o.get(k))
}

fn behaves(m: &Map<String, Value>, k: &str, v: &str) -> bool {
    match mode_on(m, k) {
        Some(Value::Bool(on)) => v.is_empty() && *on,
        Some(Value::String(s)) => !v.is_empty() && s == v,
        _ => false,
    }
}

fn accent_of(m: &Map<String, Value>) -> Option<usize> {
    let cur = mode_on(m, "accent").and_then(Value::as_str)?;
    ACCENTS.iter().position(|a| a.0 == cur)
}

/// Réglages que le mode n'a pas encore. La voix n'a qu'une valeur à la fois.
fn on_choices(m: &Map<String, Value>) -> Vec<(&'static str, Md)> {
    let voice = BEHAVIORS.iter().any(|b| b.0 == "voice" && behaves(m, b.0, b.1));
    let mut v: Vec<_> = BEHAVIORS
        .iter()
        .filter(|b| !behaves(m, b.0, b.1) && !(voice && b.0 == "voice"))
        .map(|b| (b.3, Md::SetOn(b.0, b.1)))
        .collect();
    if accent_of(m).is_none() {
        v.push(("Couleur d’accent", Md::SetOn("accent", ACCENTS[0].0)));
    }
    v
}

impl Ui {
    // -------------------------------------------------------------- page

    pub(super) fn modes_page(&mut self, cv: &mut Canvas, r: &Rect) -> f32 {
        self.vol_rails.clear();
        // Le mode ouvert a pu être supprimé depuis un autre appareil.
        let open = self.mode_open.as_ref().and_then(|id| self.m.mode(id)).cloned();
        let bottom = match &open {
            Some(m) => {
                let card = Rect::new(r.x, r.y, r.w, self.modes_h);
                self.glass(cv, &card, 16.0, key("card", "mode"), None, None);
                self.mode_view(cv, &Rect::new(r.x + 15.8, r.y, r.w - 31.6, self.modes_h), m)
            }
            None => self.mode_list(cv, r),
        };
        let h = bottom + FOOT - r.y;
        if (h - self.modes_h).abs() > 0.5 {
            self.modes_h = h;
            self.soon(0.0);
        }
        h
    }

    /// Un mode par ligne ; renvoie le bas.
    fn mode_list(&mut self, cv: &mut Canvas, r: &Rect) -> f32 {
        let c = self.section(cv, Rect::new(r.x, r.y, r.w, self.modes_h), "Modes");
        let mut y = r.y + 40.0;
        let modes = self.m.modes.clone();
        if modes.is_empty() {
            let hint = "Un mode prépare ton ordinateur d’un clic : il ouvre tes applis, règle le son, coupe les notifications…";
            if let Some(l) = cv.layout(hint, &HINT.line(15.4), c.w, true) {
                cv.draw(&l, c.x, y, self.t.fg3);
                y += l.h + 10.0;
            }
        }
        for m in &modes {
            let id = m.s("id");
            let item = Rect::new(c.x, y, c.w, ITEM);
            let act = Act::Md(id.into(), Md::Open);
            let h = self.hover(&act);
            self.button(cv, act, &item);
            cv.rule(c.x, y, c.w, self.t.stroke);
            cv.fill(&Rect::new(c.x - 8.0, y + 2.0, c.w + 16.0, ITEM - 4.0), 10.0, self.t.hover.fade(h));
            let chev = Rect::centered(c.right() - 7.0, item.cy(), 14.0, 14.0);
            self.chevron(cv, &chev, -90.0, h);
            let run = self.run_button(cv, id, chev.x - 8.0, item.cy());
            let running = self.m.active.as_ref().is_some_and(|a| a.0 == id);
            let room = run.x - 10.0 - c.x;
            let name = m.s("name").trim();
            cv.text(if name.is_empty() { "Mode" } else { name }, &text(13.0, 600), c.x, y + 8.0, room, self.t.fg);
            let (s, col) = if running { (format!("En cours · {}", summary(m)), self.t.ink()) } else { (summary(m), self.t.fg3) };
            cv.text(&s, &HINT, c.x, y + 28.0, room, col);
            y += ITEM;
        }
        self.add_row(cv, Act::ModeAdd, "Nouveau mode", c.x, y, c.w)
    }

    /// Page d'un mode ; renvoie son bas.
    fn mode_view(&mut self, cv: &mut Canvas, c: &Rect, m: &Map<String, Value>) -> f32 {
        let id = m.s("id");
        let (x, w) = (c.x, c.w);
        let mut y = c.y + 12.0;
        self.icon_button(cv, Act::Md(id.into(), Md::Back), &Rect::new(x - 6.0, y, 32.0, 32.0), "chevron", 90.0);
        let run = self.run_button(cv, id, c.right(), y + 16.0);
        let name = Rect::new(x + 32.0, y, run.x - 8.0 - x - 32.0, 32.0);
        self.mode_input(cv, id, Md::Name, &name, m.s("name"), "Nom du mode", &text(13.0, 600));
        y += 32.0;

        y = self.sec(cv, x, y, w, "Quand je le démarre");
        let steps: Vec<(String, String)> = m
            .get("steps")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object)
            .map(|s| (s.s("type").to_string(), step_text(s.get("value"))))
            .collect();
        for (i, (kind, value)) in steps.iter().enumerate() {
            y = self.step(cv, id, i, kind, value, x, y, w);
        }
        y = self.add_row(cv, Act::Md(id.into(), Md::StepAdd), "Ajouter une action", x, y, w);
        if self.phone_may_run(m) {
            if let Some(l) = cv.layout(PHONE_RUNS, &HINT.line(15.4), w - 28.0, true) {
                cv.icon("phone", &Rect::new(x + 2.0, y + 4.0, 15.0, 15.0), ORANGE, 2.0, false);
                cv.draw(&l, x + 28.0, y + 4.0, self.t.fg2);
                y += l.h + 8.0;
            }
        }

        y = self.sec(cv, x, y, w, "Pendant qu’il est actif");
        for (k, v, icon, label) in BEHAVIORS {
            if behaves(m, k, v) {
                let l = Line { icon, label, dim: false, act: None, open: false, del: Md::OnDel(k) };
                y = self.line_row(cv, id, &l, x, y, w);
            }
        }
        if let Some(cur) = accent_of(m) {
            let open = self.mode_row == Some(Md::AccentRow);
            let label = format!("Couleur d’accent : {}", ACCENTS[cur].0);
            let l = Line { icon: "palette", label: &label, dim: false, act: Some(Md::AccentRow), open, del: Md::OnDel("accent") };
            y = self.line_row(cv, id, &l, x, y, w);
            if open {
                for i in 0..ACCENTS.len() {
                    self.mode_swatch(cv, id, i, &Rect::new(x + 30.0 + i as f32 * 28.0, y + 4.0, 20.0, 20.0), i == cur);
                }
                y += 36.0;
            }
        }
        if !on_choices(m).is_empty() {
            y = self.add_row(cv, Act::Md(id.into(), Md::OnAdd), "Ajouter un réglage", x, y, w);
        }

        y = self.sec(cv, x, y, w, "Démarrage automatique");
        let apps: Vec<&str> = m.get("apps").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        let typing = self.mode_row == Some(Md::AppType);
        for (i, a) in apps.iter().enumerate() {
            let label = format!("Quand {} s’ouvre", app_name(a));
            let l = Line { icon: "routine", label: &label, dim: false, act: None, open: false, del: Md::AppDel(i) };
            y = self.line_row(cv, id, &l, x, y, w);
        }
        if apps.is_empty() && !typing {
            cv.rule(x, y, w, self.t.stroke);
            cv.text("Jamais : lance-le toi-même ou demande à Aeria", &SMALL, x + 2.0, y + (ROW - SMALL.line) / 2.0, w, self.t.fg3);
            y += ROW;
        }
        if typing {
            // Même hauteur que la ligne qui la remplacera : rien ne bouge sous la souris.
            cv.rule(x, y, w, self.t.stroke);
            let bw = cv.width("Ajouter", &SMALL) + 22.0;
            let ok = Rect::new(x + w - bw, y + 3.0, bw, 30.0);
            let input = Rect::new(x, y + 3.0, ok.x - 8.0 - x, 30.0);
            self.mode_input(cv, id, Md::App, &input, "", "Nom de l’appli, ex. teams", &text(12.5, 400));
            self.ghost_small(cv, Act::Md(id.into(), Md::AppOk), None, "Ajouter", &ok, 12.0, &SMALL);
            y += ROW;
        }
        y = self.add_row(cv, Act::Md(id.into(), Md::AppAdd), "Choisir une appli", x, y, w) + 14.0;

        // Supprimer, à l'écart du reste.
        let act = Act::Md(id.into(), Md::Del);
        let h = self.hover(&act);
        cv.rule(x, y, w, self.t.stroke);
        let col = RED.mix(h, self.t.fg3);
        self.button(cv, act, &Rect::new(x, y, w, ROW));
        cv.icon("trash", &Rect::new(x + 2.0, y + ROW / 2.0 - 7.5, 15.0, 15.0), col, 2.0, false);
        cv.text("Supprimer ce mode", &BODY, x + 28.0, y + (ROW - BODY.line) / 2.0, w - 28.0, col);
        y + ROW
    }

    /// Avertir : ce mode lance quelque chose sur ce PC, et le téléphone peut le démarrer.
    fn phone_may_run(&self, m: &Map<String, Value>) -> bool {
        self.m.sync_on() && self.m.settings.phone_orders && runs_things(m)
    }

    /// Démarrer ou Arrêter, calé sur son bord droit et centré sur `cy`.
    fn run_button(&mut self, cv: &mut Canvas, id: &str, right: f32, cy: f32) -> Rect {
        let running = self.m.active.as_ref().is_some_and(|a| a.0 == id);
        let (icon, label) = if running { ("stop", "Arrêter") } else { ("play", "Démarrer") };
        let w = cv.width(label, &SMALL) + 40.0;
        let r = Rect::new(right - w, cy - 15.0, w, 30.0);
        self.ghost_small(cv, Act::Md(id.into(), Md::Run), Some(icon), label, &r, 12.0, &SMALL);
        r
    }

    /// Titre d'une partie. Renvoie le bas.
    fn sec(&mut self, cv: &mut Canvas, x: f32, y: f32, w: f32, s: &str) -> f32 {
        cv.text(s, &SEC, x, y + 18.0, w, self.t.fg2);
        y + 18.0 + SEC.line + 6.0
    }

    /// Le menu ouvert par `act` se place sous cette ligne.
    fn menu_under(&mut self, cv: &Canvas, act: &Act, r: &Rect) {
        if self.popup == Some(Popup::Menu) && self.menu_for.as_ref() == Some(act) {
            self.anchor = cv.to_view(&Rect { w: r.w.min(300.0), ..*r });
        }
    }

    /// « + Ajouter… », en couleur d'accent. Renvoie le bas.
    fn add_row(&mut self, cv: &mut Canvas, act: Act, label: &str, x: f32, y: f32, w: f32) -> f32 {
        let r = Rect::new(x, y, w, ROW);
        self.menu_under(cv, &act, &r);
        let h = self.hover(&act);
        self.button(cv, act, &r);
        cv.rule(x, y, w, self.t.stroke);
        cv.fill(&Rect::new(x - 8.0, y + 2.0, w + 16.0, ROW - 4.0), 10.0, self.t.hover.fade(h));
        let a = self.t.ink();
        cv.icon("plus", &Rect::new(x + 2.0, r.cy() - 7.5, 15.0, 15.0), a, 2.0, false);
        cv.text(label, &BODY, x + 28.0, r.cy() - BODY.line / 2.0, w - 28.0, a);
        y + ROW
    }

    /// Une ligne : icône, phrase, chevron si elle se modifie, croix. Renvoie le bas.
    fn line_row(&mut self, cv: &mut Canvas, id: &str, l: &Line, x: f32, y: f32, w: f32) -> f32 {
        let r = Rect::new(x, y, w, ROW);
        cv.rule(x, y, w, self.t.stroke);
        let del = Rect::new(x + w - 26.0, r.cy() - 13.0, 26.0, 26.0);
        let mut right = del.x - 6.0;
        if let Some(md) = l.act {
            let act = Act::Md(id.into(), md);
            self.menu_under(cv, &act, &r);
            let h = self.hover(&act);
            cv.fill(&Rect::new(x - 8.0, y + 2.0, w + 16.0, ROW - 4.0), 10.0, self.t.hover.fade(h));
            let turn = self.on(key("mode-turn", &act), l.open, 250.0, Ease::Smooth);
            self.button(cv, act, &r);
            right -= 18.0;
            self.chevron(cv, &Rect::new(right + 2.0, r.cy() - 7.0, 14.0, 14.0), 180.0 * turn, h);
        }
        cv.icon(l.icon, &Rect::new(x + 2.0, r.cy() - 7.5, 15.0, 15.0), self.t.fg2, 2.0, false);
        let c = if l.dim { self.t.fg3 } else { self.t.fg };
        cv.text(l.label, &BODY, x + 28.0, r.cy() - BODY.line / 2.0, right - x - 28.0, c);
        self.small_icon(cv, Act::Md(id.into(), l.del), &del, "x", 14.0, RED);
        y + ROW
    }

    fn chevron(&mut self, cv: &mut Canvas, r: &Rect, deg: f32, h: f32) {
        cv.save();
        cv.rotate_at(deg, r.cx(), r.cy());
        cv.icon("chevron", r, self.t.fg.mix(h, self.t.fg3), 2.0, false);
        cv.restore();
    }

    /// Une action, avec son réglage dessous si elle est dépliée. Renvoie le bas.
    #[allow(clippy::too_many_arguments)]
    fn step(&mut self, cv: &mut Canvas, id: &str, i: usize, kind: &str, value: &str, x: f32, y: f32, w: f32) -> f32 {
        let target = self.slide_step.as_ref().is_some_and(|t| t.0 == id && t.1 == i);
        let held = self.slide.filter(|s| s.0 == "stepvol" && target).map(|s| s.2.round().to_string());
        let value = held.as_deref().unwrap_or(value);
        let (icon, label) = step_line(kind, value);
        let act = match kind {
            "music" | "mute" => Some(Md::StepChoice(i)),
            "lock" => None,
            _ => Some(Md::StepRow(i)),
        };
        let open = act == Some(Md::StepRow(i)) && self.mode_row == act;
        let dim = kind == "open" && value.trim().is_empty();
        let y = self.line_row(cv, id, &Line { icon, label: &label, dim, act, open, del: Md::StepDel(i) }, x, y, w);
        if !open {
            return y;
        }
        let (cx, cw) = (x + 28.0, w - 28.0);
        match kind {
            "volume" => {
                let v = value.parse::<f32>().unwrap_or(0.0);
                let rail = Rect::new(cx, y + 4.0, cw, 18.0);
                self.hit(cv, Act::Slider("stepvol"), &rail, Cursor::Hand);
                if let Some(h) = self.hits.last() {
                    self.vol_rails.push((h.rect, id.into(), i));
                }
                let t = &self.t;
                let p = (v / 100.0).clamp(0.0, 1.0);
                let track = Rect::new(rail.x, rail.cy() - 2.5, rail.w, 5.0);
                cv.fill(&track, 3.0, t.press);
                if p > 0.0 {
                    let full = Rect { w: rail.w * p, ..track };
                    cv.clip(&full);
                    cv.fill(&track, 3.0, linear(full, 90.0, t.accent, t.accent2));
                    cv.pop();
                }
                let knob = Rect::centered(rail.x + 9.0 + (rail.w - 18.0) * p, rail.cy(), 18.0, 18.0);
                cv.shadow(&knob, 9.0, &[shadow(2.0, 8.0, 0.0, Color::rgba(0, 0, 0, 0.35))]);
                cv.fill(&knob, 9.0, Color::WHITE);
                y + 34.0
            }
            "wait" => {
                let r = Rect::new(cx, y + 1.0, 64.0, 30.0);
                self.mode_input(cv, id, Md::StepValue(i), &r, value, "", &text(12.5, 400));
                cv.text("secondes (60 au plus)", &HINT, r.right() + 8.0, r.cy() - HINT.line / 2.0, 160.0, self.t.fg3);
                y + 41.0
            }
            _ => {
                let pw = cv.width("Parcourir…", &SMALL) + 22.0;
                let pr = Rect::new(cx + cw - pw, y + 1.0, pw, 30.0);
                let r = Rect::new(cx, y + 1.0, pr.x - 8.0 - cx, 30.0);
                self.mode_input(cv, id, Md::StepValue(i), &r, value, "Appli, dossier, fichier ou https://…", &text(12.5, 400));
                self.ghost_small(cv, Act::Md(id.into(), Md::StepPick(i)), None, "Parcourir…", &pr, 12.0, &SMALL);
                y + 41.0
            }
        }
    }

    /// Champ d'un mode : le champ partagé s'il est en cours d'édition, sinon le texte.
    #[allow(clippy::too_many_arguments)]
    fn mode_input(&mut self, cv: &mut Canvas, id: &str, what: Md, r: &Rect, value: &str, hint: &'static str, st: &Style) {
        let editing = self.focus == Some(MODE) && self.mode_edit.as_ref().is_some_and(|e| e.0 == id && e.1 == what);
        let fk = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (id, what).hash(&mut h);
            1000 + (h.finish() % 1_000_000) as usize
        };
        self.field_box(cv, r, fk, editing);
        let inner = Rect::new(r.x + 12.0, r.y + 1.0, r.w - 24.0, r.h - 2.0);
        if editing {
            if self.fields[MODE].text().is_empty() {
                cv.text(hint, &Style { weight: 400, ..*st }, inner.x, r.cy() - st.line / 2.0, inner.w, self.t.fg3);
            }
            self.input(cv, MODE, &Rect::new(inner.x, r.cy() - st.line / 2.0, inner.w, st.line), st);
            return;
        }
        self.hit(cv, Act::Md(id.into(), what), r, Cursor::Text);
        cv.clip(&inner);
        let (s, c) = if value.is_empty() { (hint, self.t.fg3) } else { (value, self.t.fg) };
        let st = if value.is_empty() { Style { weight: 400, ..*st } } else { *st };
        cv.text(s, &st, inner.x, r.cy() - st.line / 2.0, 4000.0, c);
        cv.pop();
    }

    /// `.ghost` petit : hauteur donnée, texte 12 px, icône facultative.
    #[allow(clippy::too_many_arguments)]
    fn ghost_small(&mut self, cv: &mut Canvas, act: Act, icon: Option<&'static str>, label: &str, r: &Rect, isz: f32, st: &Style) {
        let (h, p) = (self.hover(&act), self.press(&act));
        self.button(cv, act, r);
        cv.save();
        cv.scale_at(p, p, r.cx(), r.cy());
        let t = &self.t;
        cv.fill(r, 10.0, t.hover.mix(h, t.glass_b));
        cv.border(r, 10.0, 1.0, t.stroke_hi.mix(h, t.stroke));
        let c = t.fg.mix(h, t.fg2);
        let tw = cv.width(label, st);
        let full = tw + if icon.is_some() { isz + 6.0 } else { 0.0 };
        let mut x = r.cx() - full / 2.0;
        if let Some(i) = icon {
            cv.icon(i, &Rect::new(x, r.cy() - isz / 2.0, isz, isz), c, 2.0, false);
            x += isz + 6.0;
        }
        cv.text(label, st, x, r.cy() - st.line / 2.0, tw + 2.0, c);
        cv.restore();
    }

    /// Bouton icône discret qui rougit au survol.
    fn small_icon(&mut self, cv: &mut Canvas, act: Act, r: &Rect, icon: &'static str, size: f32, hot: Color) {
        let (h, p) = (self.hover(&act), self.press(&act));
        self.button(cv, act, r);
        cv.save();
        cv.scale_at(p, p, r.cx(), r.cy());
        cv.fill(r, 10.0, self.t.hover.fade(h));
        cv.icon(icon, &Rect::centered(r.cx(), r.cy(), size, size), hot.mix(h, self.t.fg3), 2.0, false);
        cv.restore();
    }

    /// Pastille de couleur d'un mode.
    fn mode_swatch(&mut self, cv: &mut Canvas, id: &str, which: usize, r: &Rect, chosen: bool) {
        let act = Act::Md(id.into(), Md::Accent(which));
        let over = if self.is_hover(&act) { 1.15 } else { 1.0 };
        let k = self.tr(key("mswatch", &act), over, 350.0, Ease::Spring) * self.press(&act);
        self.button(cv, act, r);
        cv.save();
        cv.scale_at(k, k, r.cx(), r.cy());
        let rad = r.w / 2.0;
        let (_, a, b) = ACCENTS[which];
        let (a, b) = (Color::hex(a), Color::hex(b));
        if chosen {
            cv.shadow(r, rad, &[shadow(4.0, 14.0, -2.0, a)]);
            cv.ring(r.cx(), r.cy(), rad + 3.0, 2.0, 1.0, a);
            cv.ring(r.cx(), r.cy(), rad + 1.0, 2.0, 1.0, self.t.glass_a);
        } else {
            cv.shadow(r, rad, &[shadow(4.0, 10.0, -4.0, a)]);
        }
        cv.fill(r, rad, linear(*r, 135.0, a, b));
        if !chosen {
            cv.shadow(r, rad, &[inset(1.0, 0.0, Color::WHITE.fade(0.4))]);
        }
        cv.restore();
    }

    // -------------------------------------------------------------- pilule

    /// Largeur de la pilule du mode en cours (0 sans mode).
    pub(super) fn pill_w(&mut self, cv: &mut Canvas, max_name: f32) -> f32 {
        let Some(name) = self.m.active_mode().map(|m| m.s("name").trim().to_string()) else { return 0.0 };
        let name = if name.is_empty() { "Mode".into() } else { name };
        let st = text(11.5, 600);
        9.0 + 6.0 + 6.0 + cv.width(&name, &st).min(max_name) + 4.0 + 22.0 + 2.0
    }

    /// `.amode-pill` : pastille, nom (ouvre la page Modes), croix (arrête).
    pub(super) fn mode_pill(&mut self, cv: &mut Canvas, r: &Rect, max_name: f32) {
        let Some(m) = self.m.active_mode() else { return };
        let id = m.s("id").to_string();
        let name = m.s("name").trim().to_string();
        let name = if name.is_empty() { "Mode".to_string() } else { name };
        let since = self.mark(key("pill", &id));
        let k = if since > 0.0 { Ease::Spring.at(self.anim(since, 0.0, 500.0)) } else { 1.0 };
        let g = self.fx(cv, r, k.min(1.0), lerp(0.9, 1.0, k), 0.0, 0.0);
        let a = self.t.accent;
        cv.fill(r, r.h / 2.0, a.fade(0.16));
        cv.border(r, r.h / 2.0, 1.0, a.fade(0.45));
        let x = Rect::new(r.right() - 23.0, r.y + 1.0, 22.0, r.h - 2.0);
        let open = Rect::new(r.x, r.y, x.x - r.x, r.h);
        let ho = self.hover(&Act::PillOpen);
        self.button(cv, Act::PillOpen, &open);
        cv.save();
        cv.clip_path(&open, &pill_left(&open, r.h / 2.0));
        cv.fill(&open, 0.0, self.t.hover.fade(ho * 0.6));
        cv.pop();
        cv.restore();
        let dot = Rect::centered(r.x + 12.0, r.cy(), 6.0, 6.0);
        cv.shadow(&dot, 3.0, &[shadow(0.0, 8.0, 0.0, a)]);
        cv.fill(&dot, 3.0, a);
        let st = text(11.5, 600);
        let tx = dot.right() + 6.0;
        cv.clip(&Rect::new(tx, r.y, (x.x - 4.0 - tx).min(max_name), r.h));
        cv.text(&name, &st, tx, r.cy() - st.line / 2.0, 4000.0, self.t.fg);
        cv.pop();
        let h = self.hover(&Act::PillStop);
        self.button(cv, Act::PillStop, &x);
        cv.save();
        cv.clip_path(&x, &pill_right(&x, r.h / 2.0 - 1.0));
        cv.fill(&x, 0.0, self.t.hover.fade(h));
        cv.pop();
        cv.restore();
        cv.icon("x", &Rect::centered(x.cx(), x.cy(), 11.0, 11.0), self.t.fg.mix(h, self.t.fg2), 2.0, false);
        self.fx_end(cv, g);
    }

    // -------------------------------------------------------------- actions

    pub(super) fn mode_click(&mut self, a: Act) {
        match a {
            Act::ModeAdd => {
                let id = self.m.add_mode();
                self.open_mode(Some(id.clone()));
                self.edit_mode_field(&id, Md::Name);
                self.fields[MODE].select_all();
            }
            Act::PillOpen => {
                self.open_tab(Tab::Settings);
                self.change_setting(Act::Page(settings::first_page("modes")));
            }
            Act::PillStop => {
                if let Some(n) = self.m.stop_mode() {
                    self.say(&format!("Mode « {n} » arrêté"));
                }
                self.mode_changed();
            }
            Act::Md(id, md) => self.mode_act(&id, md),
            Act::MenuPick(i) => {
                self.popup = None;
                if let Some(a) = self.menu.get(i).map(|m| m.1.clone()) {
                    self.menu_for = None;
                    self.click(a);
                }
            }
            _ => {}
        }
    }

    fn mode_act(&mut self, id: &str, md: Md) {
        match md {
            Md::Open => self.open_mode(Some(id.into())),
            Md::Back => self.open_mode(None),
            Md::Run => {
                let running = self.m.active.as_ref().is_some_and(|a| a.0 == id);
                let name = self.m.mode(id).map(|m| m.s("name").to_string()).unwrap_or_default();
                if running {
                    self.m.stop_mode();
                    self.say(&format!("Mode « {name} » arrêté"));
                } else {
                    let steps = self.m.start_mode(id);
                    if !steps.is_empty() {
                        self.cmds.push(Cmd::Steps(steps));
                    }
                    self.marks.insert(key("pill", id), self.now);
                    self.say(&format!("Mode « {name} » démarré"));
                }
                self.mode_changed();
            }
            Md::Del => {
                if self.m.active.as_ref().is_some_and(|a| a.0 == id) {
                    self.m.stop_mode();
                }
                self.m.delete_mode(id);
                self.open_mode(None);
                self.mode_changed();
            }
            Md::Name | Md::App | Md::StepValue(_) => self.edit_mode_field(id, md),
            Md::AppAdd => {
                let items = [("Parcourir…", Md::AppPick), ("Écrire son nom", Md::AppType)];
                self.open_menu(Act::Md(id.into(), md), items.map(|(l, a)| (l.into(), Act::Md(id.into(), a))).into());
            }
            Md::AppType => {
                self.mode_row = Some(md);
                self.edit_mode_field(id, Md::App);
            }
            // Quitter le champ a déjà ajouté l'appli ; il était vide si ce bouton est encore là.
            Md::AppOk => self.mode_row = None,
            Md::AppPick => {
                self.picking = Some((id.into(), None));
                self.cmds.push(Cmd::Pick);
            }
            Md::AppDel(i) => {
                self.m.edit_mode(id, |m| {
                    if let Some(a) = m.get_mut("apps").and_then(Value::as_array_mut) {
                        if i < a.len() {
                            a.remove(i);
                        }
                    }
                });
            }
            Md::StepAdd => {
                let items = STEPS.iter().map(|(k, l)| (l.to_string(), Act::Md(id.into(), Md::SetAdd(k)))).collect();
                self.open_menu(Act::Md(id.into(), md), items);
            }
            Md::SetAdd(k) => {
                let mut at = 0;
                self.m.edit_mode(id, |m| {
                    let s = steps_of(m);
                    // Rien ne sert après le verrouillage : il reste en dernier.
                    at = s.len() - usize::from(k != "lock" && s.last().is_some_and(|l| l["type"] == "lock"));
                    s.insert(at, json!({"type": k, "value": default_value(k)}));
                });
                self.mode_row = matches!(k, "open" | "volume" | "wait").then_some(Md::StepRow(at));
                if k == "open" {
                    self.edit_mode_field(id, Md::StepValue(at));
                }
            }
            Md::StepDel(i) => {
                self.mode_row = None;
                self.m.edit_mode(id, |m| {
                    let s = steps_of(m);
                    if i < s.len() {
                        s.remove(i);
                    }
                });
            }
            Md::StepRow(_) | Md::AccentRow => self.mode_row = if self.mode_row == Some(md) { None } else { Some(md) },
            Md::StepPick(i) => {
                self.picking = Some((id.into(), Some(i)));
                self.cmds.push(Cmd::Pick);
            }
            Md::StepChoice(i) => {
                let kind = self.m.mode(id).and_then(|m| m["steps"].get(i)).map(|s| s["type"].as_str().unwrap_or("").to_string());
                let list: &[(&'static str, &str)] = if kind.as_deref() == Some("music") { &MUSIC } else { &MUTE };
                let items = list.iter().map(|(k, l)| (l.to_string(), Act::Md(id.into(), Md::SetChoice(i, k)))).collect();
                self.open_menu(Act::Md(id.into(), md), items);
            }
            Md::SetChoice(i, k) => self.m.edit_mode(id, |m| {
                if let Some(s) = steps_of(m).get_mut(i) {
                    s["value"] = json!(k);
                }
            }),
            Md::OnAdd => {
                let Some(m) = self.m.mode(id) else { return };
                let items = on_choices(m).into_iter().map(|(l, a)| (l.into(), Act::Md(id.into(), a))).collect();
                self.open_menu(Act::Md(id.into(), md), items);
            }
            Md::SetOn(k, v) => {
                self.set_behavior(id, k, if v.is_empty() { json!(true) } else { json!(v) });
                if k == "accent" {
                    self.mode_row = Some(Md::AccentRow);
                }
            }
            Md::OnDel(k) => {
                let flag = BEHAVIORS.iter().any(|b| b.0 == k && b.1.is_empty());
                self.set_behavior(id, k, if flag { json!(false) } else { json!("") });
            }
            Md::Accent(i) => {
                let v = ACCENTS.get(i).map_or("", |a| a.0);
                self.set_behavior(id, "accent", json!(v));
            }
        }
    }

    /// Page d'un mode, ou la liste ; on arrive en haut, rien de déplié.
    pub(super) fn open_mode(&mut self, id: Option<String>) {
        self.set_focus(None);
        (self.mode_open, self.mode_row, self.scroll) = (id, None, 0.0);
    }

    /// Étapes des captures hors écran.
    #[cfg(feature = "shot")]
    pub fn mode_demo(&mut self, name: &str) {
        if name == "np-modes-hover" {
            if let Some(r) = self.hits.iter().find(|h| h.act == Act::ModeAdd).map(|h| h.rect) {
                self.mouse_move(r.cx(), r.cy());
            }
            return;
        }
        let Some(id) = self.m.modes.first().map(|m| m.s("id").to_string()) else { return };
        match name {
            "set-mode" => self.mode_act(&id, Md::Open),
            "set-mode-step" => self.mode_act(&id, Md::SetAdd("open")),
            "set-mode-menu" => self.mode_act(&id, Md::StepAdd),
            "set-mode-end" => {
                self.popup = None;
                self.mode_act(&id, Md::SetOn("accent", "rose"));
                self.scroll = self.scroll_max + 200.0;
            }
            _ => self.mode_click(Act::ModeAdd),
        }
    }

    fn set_behavior(&mut self, id: &str, k: &str, v: Value) {
        self.m.edit_mode(id, |m| {
            if !m.get("on").is_some_and(Value::is_object) {
                m.insert("on".into(), json!({}));
            }
            m["on"][k] = v;
        });
        self.mode_changed();
    }

    /// Thème et mini-dock suivent les réglages que le mode impose.
    pub(super) fn mode_changed(&mut self) {
        self.t = Theme::new(&self.m.settings);
        self.retint(false);
        self.cmds.push(Cmd::Mini);
    }

    fn open_menu(&mut self, from: Act, items: Vec<(String, Act)>) {
        if self.popup == Some(Popup::Menu) && self.menu_for.as_ref() == Some(&from) {
            self.popup = None;
            self.menu_for = None;
            return;
        }
        self.set_focus(None);
        self.menu = items;
        self.menu_for = Some(from);
        self.open_popup(Popup::Menu);
    }

    /// Le champ partagé passe à ce champ-ci, avec sa valeur.
    fn edit_mode_field(&mut self, id: &str, what: Md) {
        self.set_focus(None);
        let value = self.m.mode(id).map_or(String::new(), |m| match what {
            Md::Name => m.s("name").to_string(),
            Md::StepValue(i) => step_text(m["steps"].get(i).and_then(|s| s.get("value"))),
            _ => String::new(),
        });
        self.fields[MODE].set_text(&value);
        self.mode_edit = Some((id.into(), what));
        self.set_focus(Some(MODE));
    }

    /// Champ quitté (ou Entrée) : la valeur rejoint le mode.
    pub(super) fn commit_mode_field(&mut self) {
        let Some((id, what)) = self.mode_edit.clone() else { return };
        let t = self.fields[MODE].text();
        match what {
            Md::Name => self.m.edit_mode(&id, |m| {
                m.insert("name".into(), json!(t));
            }),
            Md::StepValue(i) => self.m.edit_mode(&id, |m| {
                if let Some(s) = m.get_mut("steps").and_then(|s| s.get_mut(i)) {
                    s["value"] = if s["type"] == "wait" { json!(t.trim().parse::<i64>().unwrap_or(0).clamp(0, 60)) } else { json!(t) };
                }
            }),
            // Ajoutée même sans « Ajouter » : un clic ailleurs ne perd pas ce qui est écrit.
            Md::App => {
                if self.add_app(&id, &t) {
                    self.mode_row = None;
                }
            }
            _ => {}
        }
    }

    /// Entrée dans un champ de mode.
    pub(super) fn submit_mode_field(&mut self) {
        self.set_focus(None);
    }

    /// Vrai si l'appli est dans la liste.
    fn add_app(&mut self, id: &str, input: &str) -> bool {
        let file = app_file(input).to_string();
        if file.is_empty() {
            return false;
        }
        let low = file.to_lowercase();
        if low.ends_with(".lnk") || low.ends_with(".url") {
            self.say("Choisis l’exécutable de l’appli (.exe), pas un raccourci.");
            return false;
        }
        self.m.edit_mode(id, |m| {
            if !m.get("apps").is_some_and(Value::is_array) {
                m.insert("apps".into(), json!([]));
            }
            let apps = m.get_mut("apps").and_then(Value::as_array_mut).unwrap_or_else(|| unreachable!());
            if !apps.iter().filter_map(Value::as_str).any(|a| app_id(a) == app_id(&file)) {
                apps.push(json!(file));
            }
        });
        true
    }

    /// Fichier choisi dans la fenêtre « Parcourir… ».
    pub fn picked(&mut self, now: f64, path: String) {
        self.now = now;
        let Some((id, step)) = self.picking.take() else { return };
        if path.is_empty() {
            return;
        }
        match step {
            None => {
                self.add_app(&id, &path);
            }
            Some(i) => self.m.edit_mode(&id, |m| {
                if let Some(s) = m.get_mut("steps").and_then(|s| s.get_mut(i)) {
                    s["value"] = json!(path);
                }
            }),
        }
    }

    /// Une appli surveillée vient de s'ouvrir : le premier mode qui l'attend démarre.
    pub fn app_started(&mut self, now: f64, app: &str) {
        self.now = now;
        let Some(id) = self.m.mode_for_app(app) else { return };
        if let Some(name) = self.begin_mode(&id) {
            self.say(&format!("Mode « {name} » démarré ({})", app_file(app)));
        }
    }

    /// Démarre un mode sans qu'on ait cliqué ici ; renvoie son nom, ou rien s'il n'existe plus.
    pub(super) fn begin_mode(&mut self, id: &str) -> Option<String> {
        let name = self.m.mode(id)?.s("name").trim().to_string();
        let steps = self.m.start_mode(id);
        if !steps.is_empty() {
            self.cmds.push(Cmd::Steps(steps));
        }
        self.marks.insert(key("pill", id), self.now);
        self.mode_changed();
        Some(if name.is_empty() { "Mode".into() } else { name })
    }

    /// Curseur de volume d'une étape relâché.
    pub(super) fn step_volume(&mut self, v: f32) {
        let Some((id, i)) = self.slide_step.take() else { return };
        let v = ((v / 5.0).round() * 5.0).clamp(0.0, 100.0) as i64;
        self.m.edit_mode(&id, |m| {
            if let Some(s) = m.get_mut("steps").and_then(|s| s.get_mut(i)) {
                s["value"] = json!(v);
            }
        });
    }
}

/// Moitié gauche arrondie d'une pilule.
fn pill_left(r: &Rect, rad: f32) -> Vec<Seg> {
    vec![
        Seg::Move(r.right(), r.y),
        Seg::Line(r.x + rad, r.y),
        Seg::Arc(rad, rad, 0.0, false, false, r.x + rad, r.bottom()),
        Seg::Line(r.right(), r.bottom()),
        Seg::Close,
    ]
}

/// Moitié droite arrondie d'une pilule.
fn pill_right(r: &Rect, rad: f32) -> Vec<Seg> {
    vec![
        Seg::Move(r.x, r.y),
        Seg::Line(r.right() - rad, r.y),
        Seg::Arc(rad, rad, 0.0, false, true, r.right() - rad, r.bottom()),
        Seg::Line(r.x, r.bottom()),
        Seg::Close,
    ]
}

/// Étapes d'un mode, créées au besoin.
fn steps_of(m: &mut Map<String, Value>) -> &mut Vec<Value> {
    if !m.get("steps").is_some_and(Value::is_array) {
        m.insert("steps".into(), json!([]));
    }
    m.get_mut("steps").and_then(Value::as_array_mut).unwrap_or_else(|| unreachable!())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::{Px, Surface};
    use crate::{model::Model, store::Store};

    /// La page dessinée pour de vrai, cliquée à la souris.
    struct Page {
        ui: Ui,
        cv: Canvas,
        s: Surface,
        now: f64,
    }

    impl Page {
        fn draw(&mut self) {
            for _ in 0..8 {
                self.now += 200.0;
                self.cv.begin(&self.s, &Px { left: 0, top: 0, right: 1000, bottom: 900 }).unwrap();
                self.ui.draw(&mut self.cv, 0.0, 0.0, self.now);
                self.cv.end().unwrap();
            }
        }
        fn click(&mut self, a: Act) {
            self.draw();
            let r = self.ui.hits.iter().rev().find(|h| h.act == a).unwrap_or_else(|| panic!("{a:?} absent")).rect;
            self.ui.mouse_move(r.cx(), r.cy());
            self.ui.mouse_down(false);
            self.draw();
            self.ui.mouse_up();
            self.draw();
        }
        /// Choix du menu ouvert, par son libellé.
        fn pick(&mut self, label: &str) {
            let i = self.ui.menu.iter().position(|m| m.0 == label).unwrap_or_else(|| panic!("{label} absent"));
            self.click(Act::MenuPick(i));
        }
        fn type_in(&mut self, s: &str) {
            s.encode_utf16().for_each(|c| self.ui.char(c));
        }
    }

    #[test]
    fn avertissement_des_actions_sensibles() {
        let dir = std::env::temp_dir().join(format!("aeria-modes-avis-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut ui = Ui::new(Model::load(Store::at(dir.clone())));
        let mode = |v: &str| json!({"steps": [{"type": "volume", "value": 20}, {"type": "open", "value": v}]}).as_object().unwrap().clone();
        let exe = mode("C:\\Jeux\\jeu.exe");
        assert!(!ui.phone_may_run(&exe), "sans compte, aucun téléphone ne le démarre");
        ui.m.sync_start(false);
        assert!(ui.phone_may_run(&exe) && ui.phone_may_run(&mode("firefox")) && ui.phone_may_run(&mode("steam://run/1")));
        assert!(!ui.phone_may_run(&mode("HTTPS://exemple.fr")) && !ui.phone_may_run(&mode(" ")));
        ui.m.set("phoneOrders", false);
        assert!(!ui.phone_may_run(&exe));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn mode_cree_a_la_souris() {
        let dir = std::env::temp_dir().join(format!("aeria-page-modes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut ui = Ui::new(Model::load(Store::at(dir.clone())));
        ui.open_tab(Tab::Settings);
        ui.set_state(State::Panel, 0.0);
        ui.change_setting(Act::Page(settings::first_page("modes")));
        let mut p = Page { ui, cv: Canvas::new(1.0).unwrap(), s: Surface::new(1000, 900).unwrap(), now: 1e5 };

        p.click(Act::ModeAdd);
        p.type_in("Révisions");
        let id = p.ui.m.modes[0].s("id").to_string();
        let md = |m: Md| Act::Md(id.clone(), m);
        p.click(md(Md::StepAdd));
        p.pick("Verrouiller la session");
        p.click(md(Md::StepAdd));
        p.pick("Ouvrir une appli, un fichier ou un site");
        p.type_in("https://exemple.fr");
        p.click(md(Md::OnAdd));
        p.pick("Notifications sans son");
        p.click(md(Md::AppAdd));
        p.pick("Écrire son nom");
        p.type_in("teams");
        p.click(md(Md::AppOk));
        assert!(p.ui.mode_row.is_none());

        let m = p.ui.m.modes[0].clone();
        assert_eq!(m.s("name"), "Révisions");
        assert_eq!(m["steps"], json!([{"type": "open", "value": "https://exemple.fr"}, {"type": "lock", "value": "now"}]));
        assert_eq!((&m["apps"], &m["on"]), (&json!(["teams"]), &json!({"silent": true})));

        // La croix d'une ligne ne la déplie pas ; le retour montre la liste.
        p.click(md(Md::StepDel(0)));
        p.click(md(Md::OnDel("silent")));
        assert_eq!(summary(&p.ui.m.modes[0]), "1 action · démarre avec teams");
        p.click(md(Md::Back));
        p.click(md(Md::Open));
        p.click(md(Md::Del));
        assert!(p.ui.m.modes.is_empty() && p.ui.mode_open.is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
