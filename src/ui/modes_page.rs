//! Page « Modes » des Réglages, pilule du mode en cours dans la barre, démarrage par l'ouverture d'une appli
//!. Le modèle est dans `modes.rs`.
//!
//! Les champs de texte d'un mode (nom, appli à ajouter, valeur d'une étape) partagent un seul `Field` : celui
//! qu'on clique le reçoit, les autres s'affichent en texte simple.

use super::settings::FOOT;
use super::*;
use crate::model::ACCENTS;
use crate::modes::{app_file, app_id, default_value, step_text, MUSIC, MUTE, STEPS, VOICE};
use serde_json::{json, Map, Value};

/// Ce qu'on fait à un mode.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Md {
    Run,
    Del,
    Name,
    App,
    AppAdd,
    AppPick,
    AppDel(usize),
    StepAdd,
    StepDel(usize),
    StepPick(usize),
    /// menu des sortes d'étapes
    StepType(usize),
    SetType(usize, &'static str),
    /// menu « Musique » ou « Son »
    StepChoice(usize),
    SetChoice(usize, &'static str),
    /// champ d'une étape (chemin, secondes)
    StepValue(usize),
    VoiceMenu,
    SetVoice(&'static str),
    Switch(&'static str),
    /// couleur imposée ; `usize::MAX` = inchangée
    Accent(usize),
}

const SWITCHES: [(&str, &str, &str); 3] = [
    ("silent", "Notifications sans son", "rappels et minuteur s’affichent sans sonner"),
    ("noTrackCard", "Ne pas montrer le morceau à chaque changement", "la carte musique reste rangée"),
    ("noLyrics", "Paroles du mini-dock coupées", "pas de paroles quand le dock est rangé"),
];
const HINT: Style = text(11.0, 400);
const SMALL: Style = text(12.0, 400);
const BODY: Style = text(13.0, 400);
const RED: Color = Color::hex(0xff7b8a);

fn sec_style() -> Style {
    text(10.5, 650).spaced(0.6)
}

fn mode_on<'a>(m: &'a Map<String, Value>, k: &str) -> Option<&'a Value> {
    m.get("on").and_then(|o| o.get(k))
}

impl Ui {
    // -------------------------------------------------------------- page

    pub(super) fn modes_page(&mut self, cv: &mut Canvas, r: &Rect) -> f32 {
        let top = r.y;
        let c = self.section(cv, Rect::new(r.x, top, r.w, self.modes_h), "Modes");
        let mut y = top + 38.6;
        let hint = "Un mode lance d’abord ses étapes de démarrage (ouvrir tes applis, régler le volume, lancer la \
                    musique…), puis reste en cours : une pastille s’affiche dans la barre et ses comportements \
                    s’appliquent jusqu’à ce que tu l’arrêtes. Aeria peut aussi le démarrer : « lance le mode travail ».";
        if let Some(l) = cv.layout(hint, &HINT.line(15.4), c.w, true) {
            cv.draw(&l, c.x, y, self.t.fg3);
            y += l.h;
        }
        y += 10.0;
        self.vol_rails.clear();
        let ids: Vec<String> = self.m.modes.iter().map(|m| m.s("id").to_string()).collect();
        if ids.is_empty() {
            cv.text("Aucun mode pour l’instant.", &HINT, c.x, y, c.w, self.t.fg3);
            y += HINT.line + 8.0;
        }
        for id in &ids {
            y = self.mode_block(cv, &c, y, id) + 9.0;
        }
        let w = cv.width("Nouveau mode", &BODY) + 56.0;
        self.ghost_icon(cv, Act::ModeAdd, "plus", "Nouveau mode", &Rect::new(c.x, y, w, 30.0));
        y += 30.0 + 8.0;
        let h = y + FOOT - top;
        if (h - self.modes_h).abs() > 0.5 {
            self.modes_h = h;
            self.soon(0.0);
        }
        h
    }

    /// Bloc d'un mode ; renvoie son bas.
    fn mode_block(&mut self, cv: &mut Canvas, c: &Rect, y: f32, id: &str) -> f32 {
        let Some(m) = self.m.mode(id).cloned() else { return y };
        let running = self.m.active.as_ref().is_some_and(|a| a.0 == id);
        let k = key("amode", id);
        let h = self.block_h.get(id).copied().unwrap_or(300.0);
        let b = Rect::new(c.x, y, c.w, h);
        let on = self.on(key("amode-on", id), running, 300.0, Ease::Css);
        let pop = self.mark(k.clone());
        let p = if pop > 0.0 { Ease::Spring.at(self.anim(pop, 0.0, 450.0)) } else { 1.0 };
        let g = self.fx(cv, &b, p.min(1.0), lerp(0.9, 1.0, p), 0.0, 0.0);
        let t = &self.t;
        let a = t.accent;
        if on > 0.003 {
            cv.border(&b.inset(-3.0), 16.0, 3.2, a.fade(0.16 * on));
        }
        cv.fill(&b, 13.0, t.glass_b);
        cv.border(&b, 13.0, 1.0, a.fade(0.7).mix(on, t.stroke));

        let (x, w) = (c.x + 10.0, c.w - 20.0);
        self.modes_w = w;
        let mut yy = y + 10.0;

        // En-tête : nom, Démarrer / Arrêter, supprimer.
        let label = if running { "Arrêter" } else { "Démarrer" };
        let st = text(13.0, if running { 400 } else { 600 });
        let rw = cv.width(label, &st) + 46.0;
        let del = Rect::new(x + w - 30.0, yy + 1.0, 30.0, 30.0);
        let run = Rect::new(del.x - 6.0 - rw, yy, rw, 32.0);
        let name = Rect::new(x, yy, run.x - 6.0 - x, 32.0);
        let nm = m.s("name").to_string();
        self.mode_input(cv, id, Md::Name, &name, &nm, "Nom du mode", &text(13.0, 600));
        let act = Act::Md(id.into(), Md::Run);
        if running {
            self.ghost_small(cv, act, Some("stop"), label, &run, 12.0, &BODY);
        } else {
            self.primary(cv, act, "play", label, &run, &st);
        }
        self.small_icon(cv, Act::Md(id.into(), Md::Del), &del, "trash", 15.0, RED);
        yy += 32.0 + 10.0;

        // Applis qui démarrent le mode.
        yy = self.sec(cv, x, yy, w, "Démarre quand une de ces applis s’ouvre") + 3.8;
        yy = self.app_chips(cv, id, &m, x, yy, w) + 6.0;
        let st = SMALL;
        let pick = cv.width("Parcourir…", &st) + 22.0;
        let add = cv.width("Ajouter", &st) + 22.0;
        let pr = Rect::new(x + w - pick, yy, pick, 30.0);
        let ar = Rect::new(pr.x - 6.0 - add, yy, add, 30.0);
        let input = Rect::new(x, yy, ar.x - 6.0 - x, 30.0);
        self.mode_input(cv, id, Md::App, &input, "", "Nom de l’appli, ex. teams.exe", &text(12.5, 400));
        self.ghost_small(cv, Act::Md(id.into(), Md::AppAdd), None, "Ajouter", &ar, 12.0, &st);
        self.ghost_small(cv, Act::Md(id.into(), Md::AppPick), None, "Parcourir…", &pr, 12.0, &st);
        yy += 30.0 + 10.0;

        // Étapes de démarrage.
        yy = self.sec(cv, x, yy, w, "Au démarrage");
        let steps: Vec<Map<String, Value>> =
            m.get("steps").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object).cloned().collect();
        for (i, s) in steps.iter().enumerate() {
            yy += 5.0;
            self.step_row(cv, id, i, s, x, yy, w);
            yy += 30.0;
        }
        yy += 7.0;
        let aw = cv.width("Étape", &SMALL) + 47.0;
        self.ghost_small(cv, Act::Md(id.into(), Md::StepAdd), Some("plus"), "Étape", &Rect::new(x, yy, aw, 28.0), 12.0, &SMALL);
        yy += 28.0 + 10.0;

        // Comportements tant que le mode est en cours.
        yy = self.sec(cv, x, yy, w, "Tant que le mode est en cours") + 2.1;
        for (i, (k, label, hint)) in SWITCHES.into_iter().enumerate() {
            let on = mode_on(&m, k).and_then(Value::as_bool).unwrap_or(false);
            let act = Act::Md(id.into(), Md::Switch(k));
            self.button(cv, act.clone(), &Rect::new(x, yy, w, 36.0));
            self.opt_label(cv, x, yy, w - 50.0, label, hint, i > 0);
            self.toggle(cv, &act, &Rect::new(x + w - 42.0, yy + 6.0, 40.0, 24.0), on);
            yy += 36.0;
        }
        // Voix
        self.opt_label(cv, x, yy, w - 120.0, "Voix", "réveil par « Aeria »", true);
        let cur = mode_on(&m, "voice").and_then(Value::as_str).unwrap_or("");
        let shown = VOICE.iter().find(|v| v.0 == cur).map_or("Inchangée", |v| v.1);
        let sel = Rect::new(x + w - 114.0, yy + 4.0, 112.0, 28.0);
        self.select(cv, Act::Md(id.into(), Md::VoiceMenu), &sel, shown, &SMALL);
        yy += 36.0;
        // Couleur d'accent
        self.opt_label(cv, x, yy, w - 200.0, "Couleur d’accent", "propre à ce mode", true);
        let cur = mode_on(&m, "accent").and_then(Value::as_str).unwrap_or("");
        let n = ACCENTS.len() + 1;
        let mut sx = x + w - 2.0 - (n as f32 * 26.0 - 6.0);
        for i in 0..n {
            let which = if i == 0 { usize::MAX } else { i - 1 };
            let chosen = if i == 0 { !ACCENTS.iter().any(|a| a.0 == cur) } else { ACCENTS[i - 1].0 == cur };
            self.mode_swatch(cv, id, which, &Rect::new(sx, yy + 8.0, 20.0, 20.0), chosen);
            sx += 26.0;
        }
        yy += 36.0;
        let bottom = yy + 10.0;
        self.fx_end(cv, g);
        let h = bottom - y;
        if (h - self.block_h.get(id).copied().unwrap_or(0.0)).abs() > 0.5 {
            self.block_h.insert(id.into(), h);
            self.soon(0.0);
        }
        bottom
    }

    /// `.amode-sec` : petit titre en capitales. Renvoie le bas.
    fn sec(&mut self, cv: &mut Canvas, x: f32, y: f32, w: f32, s: &str) -> f32 {
        let st = sec_style();
        cv.text(&s.to_uppercase(), &st, x + 2.0, y, w, self.t.fg3);
        y + st.line
    }

    /// Libellé d'un comportement, sa précision à la suite ; trait au-dessus sauf pour le premier.
    #[allow(clippy::too_many_arguments)]
    fn opt_label(&mut self, cv: &mut Canvas, x: f32, y: f32, room: f32, label: &str, hint: &str, rule: bool) {
        if rule {
            cv.rule(x, y, self.modes_w, self.t.stroke);
        }
        let lw = cv.width(label, &SMALL);
        cv.text(label, &SMALL, x + 2.0, y + 18.0 - SMALL.line / 2.0, room, self.t.fg);
        let hx = x + 2.0 + lw + 4.0;
        if hx < x + room {
            cv.text(hint, &HINT, hx, y + 18.0 - SMALL.line / 2.0 + 1.0, x + room - hx, self.t.fg3);
        }
    }

    /// Pastilles des applis ; renvoie le bas (26 px au moins).
    fn app_chips(&mut self, cv: &mut Canvas, id: &str, m: &Map<String, Value>, x: f32, y: f32, w: f32) -> f32 {
        let apps: Vec<String> = m.get("apps").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
        if apps.is_empty() {
            let s = "Aucune appli : le mode ne démarre qu’à la main ou par Aeria.";
            if let Some(l) = cv.layout(s, &HINT, w, true) {
                let top = if l.h < 26.0 { y + (26.0 - l.h) / 2.0 } else { y };
                cv.draw(&l, x, top, self.t.fg3);
                return y + l.h.max(26.0);
            }
            return y + 26.0;
        }
        let st = text(12.0, 600);
        let (mut cx, mut row) = (x, y + 1.0);
        for (i, a) in apps.iter().enumerate() {
            let tw = cv.width(a, &st);
            let cw = tw + 35.0;
            if cx > x && cx + cw > x + w {
                (cx, row) = (x, row + 30.0);
            }
            let r = Rect::new(cx, row, cw, 24.0);
            cv.fill(&r, 12.0, self.t.field);
            cv.border(&r, 12.0, 1.0, self.t.stroke);
            cv.text(a, &st, r.x + 11.0, r.cy() - st.line / 2.0, tw + 2.0, self.t.fg);
            let xb = Rect::new(r.right() - 22.0, r.cy() - 9.0, 18.0, 18.0);
            let act = Act::Md(id.into(), Md::AppDel(i));
            let h = self.hover(&act);
            self.button(cv, act, &xb);
            cv.fill(&xb, 9.0, self.t.hover.fade(h));
            cv.icon("x", &Rect::centered(xb.cx(), xb.cy(), 10.0, 10.0), RED.mix(h, self.t.fg3), 2.0, false);
            cx += cw + 6.0;
        }
        row + 25.0
    }

    /// Ligne d'une étape : sorte, réglage, retirer.
    #[allow(clippy::too_many_arguments)]
    fn step_row(&mut self, cv: &mut Canvas, id: &str, i: usize, s: &Map<String, Value>, x: f32, y: f32, w: f32) {
        let kind = s.s("type");
        let label = STEPS.iter().find(|k| k.0 == kind).map_or("Ouvrir", |k| k.1);
        self.select(cv, Act::Md(id.into(), Md::StepType(i)), &Rect::new(x, y, 104.0, 30.0), label, &BODY);
        let del = Rect::new(x + w - 26.0, y + 2.0, 26.0, 26.0);
        self.small_icon(cv, Act::Md(id.into(), Md::StepDel(i)), &del, "x", 14.0, RED);
        let cx = x + 110.0;
        let cw = del.x - 6.0 - cx;
        let value = step_text(s.get("value"));
        match kind {
            "volume" => {
                let held = self.slide.filter(|s| s.0 == "stepvol").map(|s| s.2);
                let target = self.slide_step.as_ref().is_some_and(|t| t.0 == id && t.1 == i);
                let v = if target { held.unwrap_or(0.0) } else { value.parse::<f32>().unwrap_or(0.0) };
                let rail = Rect::new(cx, y + 6.0, cw - 48.0, 18.0);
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
                let out = format!("{} %", v.round() as i32);
                let st = text(12.0, 600).tabular();
                let ow = cv.width(&out, &st);
                cv.text(&out, &st, cx + cw - ow, y + 15.0 - st.line / 2.0, ow + 2.0, self.t.fg);
            }
            "music" | "mute" => {
                let list: &[(&str, &str)] = if kind == "music" { &MUSIC } else { &MUTE };
                let shown = list.iter().find(|c| c.0 == value).map_or(list[0].1, |c| c.1);
                self.select(cv, Act::Md(id.into(), Md::StepChoice(i)), &Rect::new(cx, y, cw, 30.0), shown, &text(12.5, 400));
            }
            "lock" => {
                cv.text("Verrouille la session (à mettre en dernier)", &HINT, cx, y + 15.0 - HINT.line / 2.0, cw, self.t.fg3);
            }
            "wait" => {
                let r = Rect::new(cx, y, 64.0, 30.0);
                self.mode_input(cv, id, Md::StepValue(i), &r, &value, "", &text(12.5, 400));
                cv.text("secondes", &HINT, r.right() + 8.0, y + 15.0 - HINT.line / 2.0, 80.0, self.t.fg3);
            }
            _ => {
                let pw = cv.width("Parcourir…", &SMALL) + 22.0;
                let pr = Rect::new(cx + cw - pw, y, pw, 30.0);
                let r = Rect::new(cx, y, pr.x - 8.0 - cx, 30.0);
                self.mode_input(cv, id, Md::StepValue(i), &r, &value, "Appli, dossier, fichier ou https://…", &text(12.5, 400));
                self.ghost_small(cv, Act::Md(id.into(), Md::StepPick(i)), None, "Parcourir…", &pr, 12.0, &SMALL);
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

    /// `<select>` : valeur et chevron ; le clic ouvre un menu sous lui.
    fn select(&mut self, cv: &mut Canvas, act: Act, r: &Rect, shown: &str, st: &Style) {
        let open = self.popup == Some(Popup::Menu) && self.menu_for.as_ref() == Some(&act);
        let h = self.hover(&act);
        self.button(cv, act, r);
        cv.fill(r, 10.0, self.t.field);
        cv.border(r, 10.0, 1.0, self.t.accent.fade(0.65).mix(if open { 1.0 } else { 0.0 }, self.t.stroke_hi.mix(h, self.t.stroke)));
        cv.text(shown, st, r.x + 12.0, r.cy() - st.line / 2.0, r.w - 34.0, self.t.fg);
        cv.icon("chevron", &Rect::centered(r.right() - 14.0, r.cy() + 0.3, 12.0, 12.0), self.t.fg2, 2.5, false);
        if open {
            self.anchor = cv.to_view(r);
        }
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

    /// Pastille de couleur d'un mode ; la première (`usize::MAX`) veut dire « inchangée ».
    fn mode_swatch(&mut self, cv: &mut Canvas, id: &str, which: usize, r: &Rect, chosen: bool) {
        let act = Act::Md(id.into(), Md::Accent(which));
        let over = if self.is_hover(&act) { 1.15 } else { 1.0 };
        let k = self.tr(key("mswatch", &act), over, 350.0, Ease::Spring) * self.press(&act);
        self.button(cv, act, r);
        cv.save();
        cv.scale_at(k, k, r.cx(), r.cy());
        let rad = r.w / 2.0;
        if which == usize::MAX {
            let t = &self.t;
            if chosen {
                cv.ring(r.cx(), r.cy(), rad + 3.0, 2.0, 1.0, t.fg2);
                cv.ring(r.cx(), r.cy(), rad + 1.0, 2.0, 1.0, t.glass_a);
            }
            cv.fill(r, rad, t.field);
            cv.border(r, rad, 1.0, t.stroke_hi);
            let d = rad * 0.7;
            cv.stroke_path(&[Seg::Move(r.cx() - d, r.cy() + d), Seg::Line(r.cx() + d, r.cy() - d)], 1.6, t.fg3);
        } else {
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
                self.marks.insert(key("amode", &id), self.now);
                self.edit_mode_field(&id, Md::Name);
                self.fields[MODE].select_all();
            }
            Act::PillOpen => {
                self.open_tab(Tab::Settings);
                self.change_setting(Act::Page(5));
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
            Md::Run => {
                let running = self.m.active.as_ref().is_some_and(|a| a.0 == id);
                let name = self.m.mode(id).map(|m| m.s("name").to_string()).unwrap_or_default();
                if running {
                    self.m.stop_mode();
                    self.say(&format!("Mode « {name} » arrêté"));
                } else {
                    let steps = self.m.start_mode(id);
                    let none = if steps.is_empty() { " (aucune étape)" } else { "" };
                    if !steps.is_empty() {
                        self.cmds.push(Cmd::Steps(steps));
                    }
                    self.marks.insert(key("pill", id), self.now);
                    self.say(&format!("Mode « {name} » démarré{none}"));
                }
                self.mode_changed();
            }
            Md::Del => {
                if self.m.active.as_ref().is_some_and(|a| a.0 == id) {
                    self.m.stop_mode();
                }
                self.m.delete_mode(id);
                self.block_h.remove(id);
                self.mode_changed();
            }
            Md::Name | Md::App | Md::StepValue(_) => self.edit_mode_field(id, md),
            Md::AppAdd => {
                let editing = self.mode_edit.as_ref().is_some_and(|e| e.0 == id && e.1 == Md::App);
                if editing {
                    let t = self.fields[MODE].text();
                    self.fields[MODE].clear();
                    self.add_app(id, &t);
                }
            }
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
            Md::StepAdd => self.m.edit_mode(id, |m| steps_of(m).push(json!({"type": "open", "value": ""}))),
            Md::StepDel(i) => {
                self.set_focus(None);
                self.m.edit_mode(id, |m| {
                    let s = steps_of(m);
                    if i < s.len() {
                        s.remove(i);
                    }
                });
            }
            Md::StepPick(i) => {
                self.picking = Some((id.into(), Some(i)));
                self.cmds.push(Cmd::Pick);
            }
            Md::StepType(i) => {
                let items = STEPS.iter().map(|(k, l)| (l.to_string(), Act::Md(id.into(), Md::SetType(i, k)))).collect();
                self.open_menu(Act::Md(id.into(), md), items);
            }
            Md::SetType(i, k) => {
                self.set_focus(None);
                self.m.edit_mode(id, |m| {
                    if let Some(s) = steps_of(m).get_mut(i) {
                        *s = json!({"type": k, "value": default_value(k)});
                    }
                });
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
            Md::VoiceMenu => {
                let items = VOICE.iter().map(|(k, l)| (l.to_string(), Act::Md(id.into(), Md::SetVoice(k)))).collect();
                self.open_menu(Act::Md(id.into(), md), items);
            }
            Md::SetVoice(v) => {
                self.set_behavior(id, "voice", json!(v));
            }
            Md::Switch(k) => {
                let on = self.m.mode(id).and_then(|m| mode_on(m, k)).and_then(Value::as_bool).unwrap_or(false);
                self.set_behavior(id, k, json!(!on));
            }
            Md::Accent(i) => {
                let v = ACCENTS.get(i).map_or("", |a| a.0);
                self.set_behavior(id, "accent", json!(v));
            }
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
            _ => {}
        }
    }

    /// Entrée dans un champ de mode.
    pub(super) fn submit_mode_field(&mut self) {
        if let Some((id, Md::App)) = self.mode_edit.clone() {
            let t = self.fields[MODE].text();
            self.fields[MODE].clear();
            return self.add_app(&id, &t);
        }
        self.set_focus(None);
    }

    fn add_app(&mut self, id: &str, input: &str) {
        let file = app_file(input).to_string();
        if file.is_empty() {
            return;
        }
        let low = file.to_lowercase();
        if low.ends_with(".lnk") || low.ends_with(".url") {
            return self.say("Choisis l’exécutable de l’appli (.exe), pas un raccourci.");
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
    }

    /// Fichier choisi dans la fenêtre « Parcourir… ».
    pub fn picked(&mut self, now: f64, path: String) {
        self.now = now;
        let Some((id, step)) = self.picking.take() else { return };
        if path.is_empty() {
            return;
        }
        match step {
            None => self.add_app(&id, &path),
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
        let steps = self.m.start_mode(&id);
        if !steps.is_empty() {
            self.cmds.push(Cmd::Steps(steps));
        }
        let name = self.m.mode(&id).map(|m| m.s("name").trim().to_string()).unwrap_or_default();
        let name = if name.is_empty() { "Mode".into() } else { name };
        self.marks.insert(key("pill", &id), now);
        self.say(&format!("Mode « {name} » démarré ({})", app_file(app)));
        self.mode_changed();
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
