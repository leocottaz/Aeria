//! Page « Aeria » des Réglages : façon de joindre le
//! modèle, clés chiffrées, qualité, modèle, outils permis, instructions. Sans les serveurs MCP.

use super::settings::FOOT;
use super::*;
use crate::chat::{self, prompts::Route, Check};
use crate::keys;
use std::borrow::Cow;

const LABEL: Style = text(12.0, 400);
const HINT: Style = text(11.0, 400);
const NOTE: Style = text(11.5, 400);
const STATUS: Style = text(12.0, 400);
const INSTALL: &str = "irm https://claude.ai/install.ps1 | iex";
const GREEN: Color = Color::hex(0x3ddc84);
const BAD: Color = Color::hex(0xff7b8a);

/// Morceau d'une ligne d'état (`.key-status`) : texte, lien, code ou petit bouton.
enum Bit {
    Key,
    Text(Cow<'static, str>, Option<Color>, u16),
    Link(Cow<'static, str>, Act),
    Code(&'static str),
    Button(Option<&'static str>, &'static str, Act),
}

/// Ce que les boutons de la page demandent.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Conn {
    SaveKey,
    TestKey,
    DelKey,
    Console,
    SaveFree,
    TestFree,
    DelFree,
    GetFree,
    CcCheck,
    CcLogin,
    CcCopy,
    CcDocs,
}

impl Ui {
    pub(super) fn aeria_page(&mut self, cv: &mut Canvas, r: &Rect) -> f32 {
        let s = self.m.settings.clone();
        let category = match s.backend {
            "free" => 2,
            "chatgpt" => 1,
            _ => 0,
        };
        let claude = category == 0;
        let route = chat::service(&s);

        // Hauteur d'abord : la carte de verre se dessine sous son contenu.
        let top = r.y;
        let h = self.aeria_h;
        let c = self.section(cv, Rect::new(r.x, top, r.w, h), "Connexion");
        let mut y = top + 42.4;

        let items = [("Claude", "claude"), ("ChatGPT", "chatgpt"), ("Gratuit", "free")];
        let items = items.into_iter().map(|(l, v)| (l, Act::Set("category", v))).collect();
        self.seg(cv, &Rect::new(c.x, y, c.w, 35.6), category, items);
        y += 35.6 + 11.0;
        if claude {
            let items = vec![("Abonnement Pro", Act::Set("backend", "pro")), ("Clé API", Act::Set("backend", "api"))];
            self.seg(cv, &Rect::new(c.x, y, c.w, 35.6), (s.backend == "api") as usize, items);
            y += 35.6 + 11.0;
        }
        if s.backend == "pro" {
            self.label(cv, &c, y, "Claude Code", "utilise ton abonnement, sans facturation API");
            let bits = self.cc_bits();
            y = self.status(cv, &c, y + 24.4 - 7.0, bits) + 11.0;
        }
        if s.backend == "api" {
            self.label(cv, &c, y, "Clé API Anthropic", "facturée à l'usage, en plus de l'abonnement");
            y = self.key_row(cv, &c, y + 24.4, KEY, Act::Conn(Conn::SaveKey));
            let bits = self.key_bits(Route::Api);
            y = self.status(cv, &c, y, bits) + 11.0;
        }
        if claude {
            self.label(cv, &c, y, "Qualité", "réponse rapide ou plus réfléchie");
            let on = ["low", "medium", "high"].iter().position(|e| *e == s.effort).unwrap_or(1);
            let items = [("Rapide", "low"), ("Équilibrée", "medium"), ("Approfondie", "high")];
            let items = items.into_iter().map(|(l, v)| (l, Act::Set("effort", v))).collect();
            self.seg(cv, &Rect::new(c.x, y + 24.4, c.w, 35.6), on, items);
            y += 24.4 + 35.6 + 11.0;
        }
        if s.backend == "pro" || s.backend == "api" {
            y = self.advanced(cv, &c, y - 7.0, 0, |ui, cv, y| {
                let (k, list): (_, &[(&str, &'static str)]) = if s.backend == "pro" {
                    ("ccModel", &[("Par défaut", "default"), ("Opus", "opus"), ("Sonnet", "sonnet"), ("Haiku", "haiku")])
                } else {
                    let api: &[(&str, &'static str)] = &[
                        ("Auto", "auto"),
                        ("Opus 5.5", "claude-opus-5-5"),
                        ("Sonnet 5.5", "claude-sonnet-5-5"),
                        ("Haiku 5.5", "claude-haiku-5-5"),
                    ];
                    ("model", api)
                };
                let cur = if s.backend == "pro" { s.cc_model } else { s.model.as_str() };
                let on = list.iter().position(|(_, v)| *v == cur).unwrap_or(0);
                let items = list.iter().map(|(l, v)| (*l, Act::Set(k, v))).collect();
                ui.seg(cv, &Rect::new(c.x, y, c.w, 35.6), on, items);
                let mut h = 35.6;
                if s.backend == "api" {
                    let note = "Auto : Haiku en Rapide, Sonnet en Équilibrée, Opus en Approfondie.";
                    h += 8.0 + ui.note(cv, &c, y + h + 8.0, note);
                }
                h
            }) + 11.0;
        }
        y -= 11.0;
        if claude {
            let on = s.free_fallback;
            y = self.row(cv, &c, y, "freeFallback", "Passer au modèle gratuit si Claude est indisponible", on);
        }
        if claude {
            y = self.row(cv, &c, y, "webSearch", "Chercher sur internet quand c’est utile", s.web_search);
            let note = "Claude lance une recherche web pour une actualité ou une info récente (abonnement Pro : compris ; \
                        clé API : facturé à la recherche, à activer dans la Console Anthropic).";
            y += self.note(cv, &c, y, note);
        }
        let screen = if s.backend == "free" { s.free_service != "groq" } else { claude || s.backend == "chatgpt" };
        if screen {
            y = self.row(cv, &c, y, "screenAccess", "Autoriser Aeria à regarder l’écran sur demande", s.screen_access);
            let note = "Quand tu lui demandes de regarder ton écran, Aeria en prend une capture (l’écran où est le dock, \
                        sans le dock) et l’envoie à Claude. Rien n’est capturé sinon ; la capture s’affiche dans la \
                        conversation et n’est pas conservée.";
            y += self.note(cv, &c, y, note);
        }
        if !claude || s.free_fallback {
            y += 11.0;
            if category != 1 {
                self.label(cv, &c, y, "Modèle gratuit", "tes messages partent chez ce service ; quotas limités");
                let items = vec![("Google Gemini", Act::Set("freeService", "gemini")), ("Groq", Act::Set("freeService", "groq"))];
                self.seg(cv, &Rect::new(c.x, y + 24.4, c.w, 35.6), (s.free_service == "groq") as usize, items);
                y += 24.4 + 35.6 + 11.0;
            }
            if category == 1 {
                self.label(cv, &c, y, "Clé API OpenAI", "facturée à l'usage par OpenAI, distincte de l'abonnement ChatGPT");
            }
            let at = if category == 1 { y + 24.4 } else { y };
            self.fields[FREE].set_hint(match route {
                Route::Groq => "Colle ta clé Groq…",
                Route::OpenAi => "Colle ta clé OpenAI…",
                _ => "Colle ta clé Gemini…",
            });
            y = self.key_row(cv, &c, at, FREE, Act::Conn(Conn::SaveFree));
            let bits = self.key_bits(route);
            y = self.status(cv, &c, y, bits);
            if self.chat.has_key(route) {
                y += 4.0;
                y = self.advanced(cv, &c, y, 1, |ui, cv, y| ui.free_models(cv, &c, y, route));
            }
            y += 11.0;
        }
        let h = y + FOOT - top;
        if (h - self.aeria_h).abs() > 0.5 {
            self.aeria_h = h;
            self.soon(0.0);
        }

        if self.focus != Some(INSTR) && self.fields[INSTR].text() != s.custom_instr {
            self.fields[INSTR].set_text(&s.custom_instr);
        }
        let top = top + h + 10.0;
        let c = self.section(cv, Rect::new(r.x, top, r.w, 42.4 + 24.4 + 74.6 + 11.0 - 4.0 + FOOT), "Instructions");
        self.label(cv, &c, top + 42.4, "Ce que Aeria doit savoir", "pour les nouvelles conversations");
        let b = Rect::new(c.x, top + 42.4 + 24.4, c.w, 74.6);
        self.field_box(cv, &b, INSTR, self.focus == Some(INSTR));
        self.input(cv, INSTR, &Rect::new(b.x + 11.0, b.y + 8.0, b.w - 22.0, b.h - 16.0), &text(13.0, 400).line(18.85));
        b.bottom() + 11.0 - 4.0 + FOOT - r.y
    }

    // -------------------------------------------------------------- éléments

    /// `.field > label` : libellé et précision, sur une ligne.
    fn label(&mut self, cv: &mut Canvas, c: &Rect, y: f32, label: &str, hint: &str) {
        cv.text(label, &LABEL, c.x, y, c.w, self.t.fg2);
        if !hint.is_empty() {
            // `justify-content: space-between` : la précision se range à droite.
            let lw = cv.width(label, &LABEL) + 8.0;
            let hw = cv.width(hint, &HINT).min(c.w - lw);
            cv.text(hint, &HINT, c.right() - hw, y + 1.2, hw + 1.0, self.t.fg3);
        }
    }

    /// `.adv-note` : renvoie la hauteur.
    fn note(&mut self, cv: &mut Canvas, c: &Rect, y: f32, s: &str) -> f32 {
        let Some(l) = cv.layout(s, &NOTE, c.w, true) else { return 0.0 };
        cv.draw(&l, c.x, y, self.t.fg2);
        l.h + 11.5
    }

    /// `.toggle-row` : renvoie le bas de la ligne.
    fn row(&mut self, cv: &mut Canvas, c: &Rect, y: f32, k: &'static str, label: &str, on: bool) -> f32 {
        let act = Act::Switch(k);
        self.button(cv, act.clone(), &Rect::new(c.x, y, c.w, 40.0));
        cv.rule(c.x, y, c.w, self.t.stroke);
        let st = text(12.5, 400);
        cv.text(label, &st, c.x, y + 20.0 - st.line / 2.0, c.w - 50.0, self.t.fg);
        self.toggle(cv, &act, &Rect::new(c.right() - 40.0, y + 8.0, 40.0, 24.0), on);
        y + 40.0
    }

    /// `.key-row` : champ masqué et « Enregistrer ». Renvoie le bas.
    fn key_row(&mut self, cv: &mut Canvas, c: &Rect, y: f32, f: usize, save: Act) -> f32 {
        let bw = cv.width("Enregistrer", &text(13.0, 600)) + 32.0;
        let b = Rect::new(c.x, y, c.w - bw - 8.0, 34.0);
        self.field_box(cv, &b, f, self.focus == Some(f));
        self.input(cv, f, &Rect::new(b.x + 11.0, b.y + 8.0, b.w - 22.0, b.h - 16.0), &mono(12.0, 17.4));
        self.primary_text(cv, save, "Enregistrer", &Rect::new(b.right() + 8.0, y, bw, 34.0));
        y + 34.0 + 7.0
    }

    /// `details.adv` : « Avancé : modèle », replié ou ouvert. Renvoie le bas.
    fn advanced(&mut self, cv: &mut Canvas, c: &Rect, y: f32, i: u8, body: impl FnOnce(&mut Ui, &mut Canvas, f32) -> f32) -> f32 {
        let y = y + 4.0;
        let open = self.adv.contains(&i);
        let act = Act::Adv(i);
        let st = text(12.0, 400);
        let w = cv.width("Avancé : modèle", &st);
        let r = Rect::new(c.x, y, w + 19.0, st.line);
        let h = self.hover(&act);
        self.button(cv, act, &r);
        let col = self.t.fg.mix(h, self.t.fg2);
        cv.text("Avancé : modèle", &st, c.x, y, w + 2.0, col);
        let turn = self.on(key("adv", i), open, 300.0, Ease::Smooth);
        let ic = Rect::new(c.x + w + 6.0, y + (st.line - 13.0) / 2.0, 13.0, 13.0);
        cv.save();
        cv.rotate_at(180.0 * turn, ic.cx(), ic.cy());
        cv.icon("chevron", &ic, col, 2.0, false);
        cv.restore();
        if !open {
            return y + st.line;
        }
        let top = y + st.line + 8.0;
        top + body(self, cv, top)
    }

    /// Modèles du service gratuit : « Automatique » puis ceux qu'il propose (le `<select>` du web).
    fn free_models(&mut self, cv: &mut Canvas, c: &Rect, y: f32, route: Route) -> f32 {
        let cur = self.m.settings.free_model.clone();
        let mut ids = self.chat.known_models(route);
        if !cur.is_empty() && !ids.contains(&cur) {
            ids.push(cur.clone());
        }
        ids.sort();
        ids.dedup();
        let auto = format!("Automatique ({})", self.chat.auto_model(route));
        let mut list = vec![(auto, String::new())];
        list.extend(ids.into_iter().map(|id| (id.clone(), id)));
        let (mut x, mut yy) = (c.x, y);
        for (label, id) in list {
            let w = cv.width(&label, &text(12.0, 400)) + 21.6;
            if x > c.x && x + w > c.right() {
                (x, yy) = (c.x, yy + 32.0);
            }
            let on = id == cur;
            x += self.chip(cv, Act::FreeModel(id), &label, x, yy, on) + 6.0;
        }
        yy + 26.0 - y
    }

    /// Ligne d'état de Claude Code.
    fn cc_bits(&self) -> Vec<Bit> {
        let cc = &self.chat.cc;
        match cc.found {
            None => vec![Bit::Text("Recherche de Claude Code…".into(), None, 400)],
            Some(true) => vec![
                Bit::Text("✓ Installé".into(), Some(GREEN), 600),
                Bit::Text(cc.version.clone().into(), None, 400),
                Bit::Button(Some("key"), "Se connecter", Act::Conn(Conn::CcLogin)),
                Bit::Button(None, "Vérifier", Act::Conn(Conn::CcCheck)),
            ],
            Some(false) => vec![
                Bit::Text("Claude Code n'est pas installé.".into(), Some(BAD), 600),
                Bit::Text("Dans PowerShell :".into(), None, 400),
                Bit::Code(INSTALL),
                Bit::Button(Some("copy"), "Copier", Act::Conn(Conn::CcCopy)),
                Bit::Button(None, "Vérifier", Act::Conn(Conn::CcCheck)),
                Bit::Button(None, "Aide", Act::Conn(Conn::CcDocs)),
            ],
        }
    }

    /// Ligne d'état d'une clé enregistrée (ou pas).
    fn key_bits(&self, route: Route) -> Vec<Bit> {
        let claude = route == Route::Api;
        let Some(hint) = self.chat.key_hint(route) else {
            return if claude {
                vec![Bit::Text("Aucune clé.".into(), None, 400), Bit::Link("Créer une clé sur console.anthropic.com".into(), Act::Conn(Conn::Console))]
            } else {
                vec![Bit::Text("Aucune clé.".into(), None, 400), Bit::Link(format!("Créer une clé gratuite {}", route.name()).into(), Act::Conn(Conn::GetFree))]
            };
        };
        let name = if claude { String::new() } else { format!(" {}", route.name()) };
        let mut v = vec![
            Bit::Key,
            Bit::Text(format!("Clé{name} enregistrée").into(), None, 400),
            Bit::Text(format!("••••{hint}").into(), Some(self.t.fg), 700),
            Bit::Text(", chiffrée par Windows.".into(), None, 400),
        ];
        let check = if claude { &self.chat.key_check } else { &self.chat.free_check };
        match check {
            Check::Busy => v.push(Bit::Text("Test…".into(), None, 400)),
            Check::Ok(_) => v.push(Bit::Text("✓ Connexion réussie".into(), Some(GREEN), 600)),
            Check::Bad(t) => v.push(Bit::Text(t.clone().into(), Some(BAD), 600)),
            Check::None => {}
        }
        let (test, del) = if claude { (Conn::TestKey, Conn::DelKey) } else { (Conn::TestFree, Conn::DelFree) };
        v.push(Bit::Button(None, "Tester", Act::Conn(test)));
        v.push(Bit::Button(None, "Supprimer", Act::Conn(del)));
        v
    }

    /// `.key-status` : morceaux à la suite, retour à la ligne si besoin. Renvoie le bas.
    fn status(&mut self, cv: &mut Canvas, c: &Rect, y: f32, bits: Vec<Bit>) -> f32 {
        let y = y + 7.0;
        let (mut x, mut row) = (c.x, y);
        let t = &self.t;
        let (fg, fg2, accent, hover, stroke) = (t.fg, t.fg2, t.accent, t.hover, t.stroke);
        let code_bg = if t.dark { Color::rgba(0, 0, 0, 0.3) } else { Color::rgba(255, 255, 255, 0.6) };
        let place = |w: f32, x: &mut f32, row: &mut f32| {
            if *x > c.x && *x + w > c.right() {
                (*x, *row) = (c.x, *row + 30.0);
            }
            let at = *x;
            *x += w + 6.0;
            at
        };
        for b in bits {
            match b {
                // Icône de clé en tête de « Clé enregistrée ».
                Bit::Key => {
                    let at = place(14.0, &mut x, &mut row);
                    cv.icon("key", &Rect::new(at, row + 5.0, 14.0, 14.0), fg2, 2.0, false);
                    x -= 6.0 - 4.0;
                }
                Bit::Text(s, col, weight) => {
                    let st = text(12.0, weight);
                    let w = cv.width(&s, &st);
                    if w > c.w {
                        // Long message d'erreur : sur sa propre ligne, à la largeur de la carte.
                        if x > c.x {
                            row += 30.0;
                        }
                        if let Some(l) = cv.layout(&s, &st, c.w, true) {
                            cv.draw(&l, c.x, row + 3.0, col.unwrap_or(fg2));
                            row += l.h - 18.0;
                        }
                        (x, row) = (c.x, row + 30.0);
                        continue;
                    }
                    let at = place(w, &mut x, &mut row);
                    cv.text(&s, &st, at, row + 12.0 - st.line / 2.0, w + 2.0, col.unwrap_or(fg2));
                }
                Bit::Link(s, act) => {
                    let w = cv.width(&s, &STATUS);
                    let at = place(w, &mut x, &mut row);
                    let r = Rect::new(at, row, w, 24.0);
                    let h = self.hover(&act);
                    self.hit(cv, act, &r, Cursor::Hand);
                    let base = accent.mix(0.6, fg);
                    let col = base.mix(1.0 - 0.3 * h, fg);
                    cv.text(&s, &STATUS, at, row + 12.0 - STATUS.line / 2.0, w + 2.0, col);
                }
                Bit::Code(s) => {
                    let st = mono(11.5, 16.0);
                    let w = cv.width(s, &st) + 14.0;
                    let at = place(w, &mut x, &mut row);
                    let r = Rect::new(at, row + 1.0, w, 22.0);
                    cv.fill(&r, 6.0, code_bg);
                    cv.text(s, &st, at + 7.0, r.cy() - 8.0, w, fg);
                }
                Bit::Button(icon, label, act) => {
                    let st = text(11.5, 400);
                    let iw = if icon.is_some() { 18.0 } else { 0.0 };
                    let w = cv.width(label, &st) + 18.0 + iw;
                    let at = place(w, &mut x, &mut row);
                    let r = Rect::new(at, row, w, 24.0);
                    let (h, p) = (self.hover(&act), self.press(&act));
                    self.button(cv, act, &r);
                    cv.save();
                    cv.scale_at(p, p, r.cx(), r.cy());
                    cv.fill(&r, 8.0, hover.fade(h));
                    cv.border(&r, 8.0, 1.0, stroke);
                    let col = fg.mix(h, fg2);
                    if let Some(i) = icon {
                        cv.icon(i, &Rect::new(r.x + 9.0, r.cy() - 7.0, 14.0, 14.0), col, 2.0, false);
                    }
                    cv.text(label, &st, r.x + 9.0 + iw, r.cy() - st.line / 2.0, w, col);
                    cv.restore();
                }
            }
        }
        row + 24.0
    }

    // -------------------------------------------------------------- actions

    pub(super) fn aeria_click(&mut self, a: Act) {
        match a {
            Act::Set(k, v) => self.choose(k, v),
            Act::Adv(i) => {
                if !self.adv.remove(&i) {
                    self.adv.insert(i);
                }
            }
            Act::FreeModel(id) => self.m.set("freeModel", id),
            Act::Conn(c) => self.conn(c),
            _ => {}
        }
    }

    fn choose(&mut self, k: &'static str, v: &'static str) {
        let before = chat::service(&self.m.settings);
        match k {
            // Catégorie → mode de connexion ; Claude reprend son dernier mode.
            "category" => {
                let b = if v == "claude" { self.m.settings.claude_mode } else { v };
                self.m.set("backend", b);
            }
            "backend" => {
                self.m.set("backend", v);
                self.m.set("claudeMode", v);
            }
            _ => self.m.set(k, v),
        }
        if k == "category" || k == "backend" {
            self.with_chat(|c, _| {
                c.key_check = Check::None;
                c.rev += 1;
            });
            if self.m.settings.backend == "pro" && self.chat.cc.found.is_none() {
                self.with_chat(|c, w| c.check_claude(w));
            }
        }
        let after = chat::service(&self.m.settings);
        if after != before {
            // Un modèle Gemini n'existe pas chez Groq ni chez OpenAI.
            if !self.m.settings.free_model.is_empty() {
                self.m.set("freeModel", "");
            }
            self.with_chat(|c, w| {
                c.free_check = Check::None;
                if c.has_key(after) {
                    c.list_models(w, after, true);
                }
            });
        }
    }

    fn conn(&mut self, c: Conn) {
        let route = chat::service(&self.m.settings);
        match c {
            Conn::SaveKey => self.save_key(KEY),
            Conn::SaveFree => self.save_key(FREE),
            Conn::TestKey => self.with_chat(|c, w| c.test_key(w)),
            Conn::TestFree => self.with_chat(|c, w| c.list_models(w, route, false)),
            Conn::DelKey | Conn::DelFree => {
                let slot = if c == Conn::DelKey { keys::ANTHROPIC } else { route.slot() };
                if !crate::store::trial() {
                    keys::remove(self.m.keys_dir(), slot);
                }
                self.forget_key(c == Conn::DelKey);
                self.say("Clé supprimée");
            }
            Conn::Console => self.cmds.push(Cmd::Url("https://console.anthropic.com/settings/keys".into())),
            Conn::GetFree => self.cmds.push(Cmd::Url(route.key_page().into())),
            Conn::CcCheck => self.with_chat(|c, w| {
                c.cc.found = None;
                c.check_claude(w);
            }),
            Conn::CcLogin => {
                self.cmds.push(Cmd::ClaudeLogin);
                self.say("Connecte-toi dans la console qui s’ouvre");
            }
            Conn::CcCopy => {
                crate::platform::set_clipboard(&INSTALL.encode_utf16().collect::<Vec<_>>());
                self.say("Commande copiée");
            }
            Conn::CcDocs => self.cmds.push(Cmd::Url("https://code.claude.com/docs/en/setup".into())),
        }
    }

    /// Relit les clés après un changement ; remet le test à zéro.
    fn forget_key(&mut self, claude: bool) {
        let m = &self.m;
        self.chat.read_keys(m);
        if claude {
            self.chat.key_check = Check::None;
        } else {
            self.chat.free_check = Check::None;
        }
    }

    /// Entrée ou « Enregistrer » : la clé part chiffrée sur le disque, puis on la teste.
    pub(super) fn save_key(&mut self, f: usize) {
        let mut v = self.fields[f].text();
        let key = v.trim().to_string();
        crate::keys::wipe(unsafe { v.as_bytes_mut() });
        if key.is_empty() {
            return;
        }
        let claude = f == KEY;
        let route = if claude { Route::Api } else { chat::service(&self.m.settings) };
        let ok = crate::store::trial() || keys::save(self.m.keys_dir(), route.slot(), &key);
        let mut key = key;
        crate::keys::wipe(unsafe { key.as_bytes_mut() });
        self.fields[f].clear();
        self.set_focus(None);
        if !ok {
            return self.say("Impossible d'enregistrer la clé");
        }
        self.forget_key(claude);
        if crate::store::trial() {
            // En essai rien n'est écrit : la clé n'existe que pour l'écran.
            let i = keys::SLOTS.iter().position(|s| *s == route.slot()).unwrap_or(0);
            self.chat.keys[i] = Some("f1c7".into());
        }
        self.say("Clé enregistrée 🔒");
        self.with_chat(|c, w| if claude { c.test_key(w) } else { c.list_models(w, route, false) });
    }

    /// Champ des instructions quitté : le texte rejoint les réglages.
    pub(super) fn save_instructions(&mut self) {
        let t = self.fields[INSTR].text();
        if t != self.m.settings.custom_instr {
            self.m.set("customInstr", t);
        }
    }
}
