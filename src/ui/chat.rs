//! Écran Conversation : messages, Markdown, réflexion, cartes d'outils,
//! pièces jointes et saisie.

use super::*;
use crate::chat::markdown::{self, Align, Kind};
use crate::chat::{content, obj, prompts, tools};
use crate::clock::{fmt_day, fmt_when, parse_iso};
use crate::review::Row;
use serde_json::{Map, Value};

const GREEN: Color = Color::hex(0x3ddc84);
const BAD: Color = Color::hex(0xff7b8a);
const ORANGE: Color = Color::hex(0xffb547);
/// texte des bulles et des cartes
use super::tokens::{BODY_STYLE as BODY, BUBBLE_RADIUS, BUBBLE_TAIL};
const SMALL: Style = text(12.0, 400);
/// saisie : 13,5 px, interligne 1,45
const INPUT: Style = text(13.5, 400);
const SUGGEST: [&str; 3] =
    ["Rappelle-moi de faire une pause dans 45 min", "Explique-moi un concept simplement", "Aide-moi à rédiger un message"];

/// Paragraphe Markdown mis en page.
pub(super) struct Para {
    kind: Kind,
    first: bool,
    /// dernier élément de sa liste
    last: bool,
    l: Layout,
    links: Vec<(usize, usize, String)>,
    code: Vec<(usize, usize)>,
    len: usize,
    /// numéro ou puce
    marker: Option<Rc<Layout>>,
    /// `Kind::Table` : cellules mises en page (`l` n'est alors qu'une espace)
    table: Option<Table>,
}

/// Tableau mis en page : largeur des colonnes, puis hauteur et cellules de chaque ligne (l'en-tête d'abord).
pub(super) struct Table {
    cols: Vec<f32>,
    rows: Vec<(f32, Vec<Cell>)>,
    w: f32,
    h: f32,
}

struct Cell {
    l: Layout,
    links: Vec<(usize, usize, String)>,
    code: Vec<(usize, usize)>,
    len: usize,
    align: Align,
}

/// Marges intérieures d'une cellule.
const CELL_X: f32 = 9.0;
const CELL_Y: f32 = 5.0;

/// Passages de code (`…`) d'un texte mis en forme.
fn code_spans(style: &[u8]) -> Vec<(usize, usize)> {
    let mut code = Vec::new();
    let mut j = 0;
    while j < style.len() {
        if style[j] & CODE != 0 {
            let end = style[j..].iter().position(|s| s & CODE == 0).map_or(style.len(), |e| j + e);
            code.push((j, end));
            j = end;
        } else {
            j += 1;
        }
    }
    code
}

/// Mise en page d'un tableau dans `w` px : chaque colonne prend sa largeur naturelle ; trop large, elles se
/// partagent la place (les courtes gardent la leur) et le texte passe à la ligne.
fn table(cv: &mut Canvas, b: &markdown::Block, st: &Style, w: f32) -> Option<Table> {
    let n = b.align.len();
    // Une cellule vide est mise en page comme une espace.
    let txt = |c: &markdown::Block| if c.text.is_empty() { (vec![32u16], vec![0u8]) } else { (c.text.clone(), c.style.clone()) };
    let mut nat = vec![2.0 * CELL_X + 12.0; n];
    for row in &b.rows {
        for (c, cell) in row.iter().enumerate().take(n) {
            let (t, s) = txt(cell);
            if let Some(l) = cv.rich(&t, &s, st, 4000.0) {
                nat[c] = nat[c].max(l.w.ceil() + 2.0 * CELL_X);
            }
        }
    }
    let cols: Vec<f32> = if nat.iter().sum::<f32>() <= w {
        nat
    } else {
        let fair = w / n as f32;
        let mut cols: Vec<f32> = nat.iter().map(|&x| x.min(fair)).collect();
        let rest = w - cols.iter().sum::<f32>();
        let excess: f32 = nat.iter().zip(&cols).map(|(a, b)| a - b).sum();
        if excess > 0.0 {
            for c in 0..n {
                cols[c] += rest * (nat[c] - cols[c]) / excess;
            }
        }
        cols
    };
    let mut rows = Vec::new();
    let mut h = 0.0;
    for row in &b.rows {
        let mut cells = Vec::new();
        let mut rh: f32 = 0.0;
        for (c, cell) in row.iter().enumerate().take(n) {
            let (t, s) = txt(cell);
            let l = cv.rich(&t, &s, st, (cols[c] - 2.0 * CELL_X).max(10.0))?;
            rh = rh.max(l.h);
            cells.push(Cell { l, links: cell.links.clone(), code: code_spans(&cell.style), len: cell.text.len(), align: b.align[c] });
        }
        rows.push((rh + 2.0 * CELL_Y, cells));
        h += rh + 2.0 * CELL_Y;
    }
    Some(Table { w: cols.iter().sum(), cols, rows, h })
}

/// Texte mis en forme à (`px`, `py`) : fonds du code, couleur des liens et leurs zones cliquables (dans `hits`).
#[allow(clippy::too_many_arguments)]
fn ink(cv: &mut Canvas, l: &Layout, code: &[(usize, usize)], spans: &[(usize, usize, String)], len: usize, px: f32, py: f32, fg: Color, code_bg: Color, link: Color, hits: &mut Vec<(Rect, String)>) {
    for &(s, e) in code {
        for bx in l.boxes(s, e) {
            let r = Rect::new(px + bx.x, py + bx.y + (bx.h - 18.0) / 2.0, bx.w, 18.0);
            cv.fill(&r, 5.0, code_bg);
        }
    }
    for (s, e, _) in spans {
        cv.tint(l, *s, (*e).min(len), link);
    }
    cv.draw(l, px, py, fg);
    for (s, e, url) in spans {
        for bx in l.boxes(*s, (*e).min(len)) {
            hits.push((Rect::new(px + bx.x, py + bx.y, bx.w, bx.h), url.clone()));
        }
    }
}

/// Hauteur d'un paragraphe, sans ses marges.
fn para_h(p: &Para) -> f32 {
    match p.kind {
        Kind::Rule => 1.0,
        Kind::Code => p.l.h + 22.0,
        Kind::Quote => p.l.h + 4.0,
        Kind::Table => p.table.as_ref().map_or(0.0, |t| t.h),
        _ => p.l.h,
    }
}

/// Un message de l'utilisateur, ou les réponses d'Aeria qui le suivent.
enum Group {
    User { text: String, files: Vec<String> },
    /// messages `from..to` ; `live` = le tour en cours s'y ajoute
    Bot { from: usize, to: usize, via: Value, live: bool },
}

/// `.md` : marges haute et basse d'un paragraphe (avant fusion).
fn margins(p: &Para) -> (f32, f32) {
    match p.kind {
        Kind::P => (0.0, 8.0),
        Kind::H(_) => (12.0, 6.0),
        Kind::Bullet | Kind::Number(_) => (if p.first { 4.0 } else { 2.0 }, if p.last { 8.0 } else { 2.0 }),
        Kind::Quote => (6.0, 6.0),
        Kind::Rule => (10.0, 10.0),
        Kind::Code | Kind::Table => (6.0, 10.0),
    }
}

/// Rectangle aux coins différents : haut gauche, haut droit, bas droit, bas gauche.
fn corners(r: &Rect, k: [f32; 4]) -> Vec<Seg> {
    let [a, b, c, d] = k;
    vec![
        Seg::Move(r.x + a, r.y),
        Seg::Line(r.right() - b, r.y),
        Seg::Arc(b, b, 0.0, false, true, r.right(), r.y + b),
        Seg::Line(r.right(), r.bottom() - c),
        Seg::Arc(c, c, 0.0, false, true, r.right() - c, r.bottom()),
        Seg::Line(r.x + d, r.bottom()),
        Seg::Arc(d, d, 0.0, false, true, r.x, r.bottom() - d),
        Seg::Line(r.x, r.y + a),
        Seg::Arc(a, a, 0.0, false, true, r.x + a, r.y),
        Seg::Close,
    ]
}

fn plural(n: usize) -> &'static str {
    if n > 1 { "s" } else { "" }
}

impl Ui {
    /// Fait avancer la conversation : `f` reçoit le dock qu'elle peut lire et changer.
    pub fn chat_news<R>(&mut self, now: f64, f: impl FnOnce(&mut Chat, &mut World) -> R) -> R {
        self.now = now;
        let r = self.with_chat(f);
        self.next = self.next.min(now);
        r
    }
    pub fn music_playing(&self) -> bool {
        self.music.playing()
    }

    /// Morceau suivi, tel qu'Aeria le lit (`contextBlock`).
    fn music_context(&self) -> Option<String> {
        let t = self.music.track.as_ref().filter(|t| !t.title.is_empty())?;
        let mut what = format!("« {} »", t.title);
        if !t.artist.is_empty() {
            what += &format!(" de {}", t.artist);
        }
        if !t.album.is_empty() {
            what += &format!(" (album {})", t.album);
        }
        let pos = crate::model::fmt_duration(t.position(self.wall));
        let pos = if t.dur > 0 { format!("{pos} / {}", crate::model::fmt_duration(t.dur)) } else { pos };
        let app = t.source();
        let app = if app.is_empty() { String::new() } else { format!(" sur {app}") };
        Some(format!("{} : {what}, {pos}{app}", if t.playing { "en cours" } else { "en pause" }))
    }

    /// Appelle la conversation, puis montre son message et remet le texte refusé dans la saisie.
    pub(super) fn with_chat<R>(&mut self, f: impl FnOnce(&mut Chat, &mut World) -> R) -> R {
        let music = self.music_context();
        let mode = self.m.active.clone();
        let r = f(&mut self.chat, &mut World { m: &mut self.m, cmds: &mut self.cmds, music });
        if self.m.active != mode {
            // Aeria a démarré ou arrêté un mode.
            if let Some(a) = &self.m.active {
                self.marks.insert(key("pill", &a.0), self.now);
            }
            self.mode_changed();
        }
        if let Some(t) = self.chat.toast.take() {
            self.say(&t);
        }
        if let Some(t) = self.chat.restore.take() {
            if self.fields[MSG].blank() {
                self.fields[MSG].set_text(&t);
            }
        }
        self.cmds.push(Cmd::Mini);
        r
    }

    /// Fichiers lus pour être joints : cinq au plus par message.
    pub fn add_files(&mut self, now: f64, list: Vec<Result<crate::chat::attach::Attachment, String>>) {
        self.now = now;
        self.open_tab(Tab::Chat);
        for f in list {
            if self.chat.files.len() >= 5 {
                self.say("5 fichiers au plus par message");
                break;
            }
            match f {
                Ok(a) => self.chat.files.push(a),
                Err(e) => self.say(&e),
            }
        }
        self.set_focus(Some(MSG));
        self.next = now;
    }

    /// Envoie la saisie, ou arrête la réponse en cours.
    pub(super) fn send_message(&mut self) {
        if self.chat.busy() {
            return self.with_chat(|c, w| c.cancel(w));
        }
        let typed = self.fields[MSG].text();
        if typed.trim().is_empty() && self.chat.files.is_empty() {
            return;
        }
        self.fields[MSG].clear();
        self.send_text(&typed);
    }

    pub(super) fn send_text(&mut self, typed: &str) {
        self.stick = true;
        self.with_chat(|c, w| c.send(w, typed));
    }

    /// Champ « Demander… » de la barre : vide, il ouvre la conversation ; sinon il envoie.
    pub(super) fn ask_bar(&mut self) {
        let typed = self.fields[ASK].text();
        self.open_tab(Tab::Chat);
        if typed.trim().is_empty() {
            return self.set_focus(Some(MSG));
        }
        self.fields[ASK].clear();
        self.set_focus(Some(MSG));
        self.send_text(&typed);
    }

    /// Enregistre la clé saisie (page Aeria des réglages).

    pub(super) fn chat_click(&mut self, a: Act) {
        match a {
            Act::NewChat => {
                if self.with_chat(|c, w| c.clear(w)) {
                    self.chat_seen = 0;
                    for i in 0..400 {
                        self.marks.remove(&key("msg-in", i));
                    }
                    self.set_focus(Some(MSG));
                }
            }
            Act::Suggest(i) => self.send_text(SUGGEST[i]),
            Act::Send => self.send_message(),
            Act::Unattach(i) => {
                if i < self.chat.files.len() {
                    self.chat.files.remove(i);
                }
            }
            Act::Copy(i) => {
                let t = self.group_text(i);
                crate::platform::set_clipboard(&t.encode_utf16().collect::<Vec<_>>());
                self.say("Copié");
            }
            Act::Think(k) => {
                if !self.thoughts.remove(&k) {
                    self.thoughts.insert(k);
                }
            }
            Act::OpenPath(p) => self.cmds.push(Cmd::File(p)),
            Act::Url(u) => self.cmds.push(Cmd::Url(u)),
            Act::NoteEdit(k, apply) => {
                let msg = self.chat.review.answer(&mut self.m, &k, apply);
                self.chat.rev += 1;
                if let Some(msg) = msg {
                    self.say(msg);
                }
            }
            Act::ChatSettings => {
                self.open_tab(Tab::Settings);
                self.change_setting(Act::Page(settings::first_page("aeria")));
            }
            _ => {}
        }
    }

    // -------------------------------------------------------------- regroupement

    fn groups(&self) -> Vec<Group> {
        let msgs = &self.chat.messages;
        let mut out = Vec::new();
        let mut open = false;
        for (i, m) in msgs.iter().enumerate() {
            if m["role"] == "user" {
                let last = content(m).iter().filter(|c| c["type"] == "text").last();
                if let Some(t) = last {
                    let files = m["files"].as_array().into_iter().flatten().filter_map(|f| f["name"].as_str()).map(String::from);
                    out.push(Group::User { text: t["text"].as_str().unwrap_or("").into(), files: files.collect() });
                    open = false;
                }
                continue;
            }
            if !open {
                out.push(Group::Bot { from: i, to: i + 1, via: Value::Null, live: false });
                open = true;
            }
            if let Some(Group::Bot { to, via, .. }) = out.last_mut() {
                *to = i + 1;
                if m["via"].is_object() {
                    *via = m["via"].clone();
                }
            }
        }
        if let Some(t) = &self.chat.turn {
            if !matches!(out.last(), Some(Group::Bot { .. })) {
                out.push(Group::Bot { from: msgs.len(), to: msgs.len(), via: Value::Null, live: true });
            }
            if let Some(Group::Bot { live, via, .. }) = out.last_mut() {
                *live = true;
                if t.via.is_object() {
                    *via = t.via.clone();
                }
            }
        }
        out
    }

    /// Blocs d'un groupe de réponses, tour en cours compris.
    fn group_blocks(&self, from: usize, to: usize, live: bool) -> Vec<Value> {
        let said = self.chat.messages[from..to].iter().flat_map(content);
        let now = self.chat.turn.iter().filter(|_| live).flat_map(|t| &t.blocks);
        said.chain(now).filter(|b| b.is_object()).cloned().collect()
    }

    /// Texte copié par « Copier ».
    fn group_text(&self, i: usize) -> String {
        let Some(Group::Bot { from, to, live, .. }) = self.groups().into_iter().nth(i) else { return String::new() };
        let blocks = self.group_blocks(from, to, live);
        let texts = blocks.iter().filter(|b| b["type"] == "text").map(|b| prompts::strip(b["text"].as_str().unwrap_or(""), false));
        texts.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n")
    }

    /// Résultats d'outils de la conversation, par appel.
    fn results(&self) -> HashMap<String, Value> {
        let all = self.chat.messages.iter().flat_map(content).chain(self.chat.live_results());
        all.filter(|c| c["type"] == "tool_result").map(|c| (c["tool_use_id"].as_str().unwrap_or("").to_string(), c.clone())).collect()
    }

    // -------------------------------------------------------------- dessin

    pub(super) fn chat_view(&mut self, cv: &mut Canvas, a: &Rect) {
        let sub = self.model_line();
        let y = self.view_head(cv, a, "Aeria", &sub, false);
        // Bouton « Nouvelle conversation » aligné sur le bas du titre.
        let label = "Nouvelle conversation";
        let w = cv.width(label, &BODY) + 21.0 + 15.0 + 6.0 + 2.0;
        let b = Rect::new(a.right() - w, a.y + 42.2 - 30.0, w, 30.0);
        self.ghost_icon(cv, Act::NewChat, "pen", label, &b);

        // Du bas vers le haut : saisie, pièces jointes, carte « clé manquante ».
        let mut bottom = a.bottom();
        let inner = (a.w - 14.0 - 2.0 - 6.0 - 32.0 * 3.0 - 8.0 * 3.0 + 8.0).max(40.0);
        let text_h = self.fields[MSG].height(cv, inner, &INPUT).min(128.0);
        let comp = Rect::new(a.x, bottom - (text_h + 12.0).max(32.0) - 14.0, a.w, (text_h + 12.0).max(32.0) + 14.0);
        self.composer(cv, &comp, inner, text_h);
        bottom = comp.y - 8.0;
        if !self.chat.files.is_empty() {
            bottom = self.attach_bar(cv, a, bottom) - 8.0;
        }
        if let Some((title, body)) = self.no_key() {
            bottom = self.no_key_card(cv, a, bottom, &title, &body) - 8.0;
        }
        let area = Rect::new(a.x, a.y, a.w, bottom - a.y + 8.0);

        // Messages : défilent, restent collés en bas tant qu'on n'est pas remonté.
        let groups = self.groups();
        if self.chat_seen > groups.len() {
            self.chat_seen = groups.len();
        }
        let results = self.results();
        let empty = groups.is_empty() && self.chat.notice.is_none();
        self.scroller(cv, &area, y, |ui, cv, r| {
            if empty {
                return ui.empty_chat(cv, r);
            }
            let mut top = r.y;
            for (i, g) in groups.iter().enumerate() {
                if i > 0 {
                    top += 14.0;
                }
                top += ui.group(cv, r, top, i, g, &results);
            }
            if let Some(n) = ui.chat.notice.clone() {
                top += 14.0 + ui.chat_notice(cv, r, top, &n);
            }
            top - r.y
        });
        self.chat_seen = groups.len();
        if self.stick && self.scroll < self.scroll_max - 0.5 {
            self.scroll = self.scroll_max;
            self.soon(16.0);
        }
    }

    /// `#chatModel`
    fn model_line(&self) -> String {
        let s = &self.m.own;
        let effort = format!("réflexion {}", match s.effort { "low" => "rapide", "high" => "approfondie", _ => "équilibrée" });
        let free = if s.free_model.is_empty() { String::new() } else { format!(" · {}", s.free_model) };
        match s.backend {
            "pro" => {
                let m = match s.cc_model { "opus" => "Opus", "sonnet" => "Sonnet", "haiku" => "Haiku", _ => "modèle par défaut" };
                format!("Abonnement Pro · {m} · {effort}")
            }
            "chatgpt" => format!("ChatGPT{free}"),
            "free" => format!("Gratuit · {}{free}", if s.free_service == "groq" { "Groq" } else { "Gemini" }),
            _ => {
                let id = crate::chat::api::model(s);
                let name = match id { "claude-opus-5-5" => "Opus 5.5", "claude-sonnet-5-5" => "Sonnet 5.5", "claude-haiku-5-5" => "Haiku 5.5", x => x };
                format!("API · {name} · {effort}")
            }
        }
    }

    /// `.ghost` avec une icône.
    pub(super) fn ghost_icon(&mut self, cv: &mut Canvas, act: Act, icon: &'static str, label: &str, r: &Rect) {
        let (h, p) = (self.hover(&act), self.press(&act));
        self.button(cv, act, r);
        cv.save();
        cv.scale_at(p, p, r.cx(), r.cy());
        let t = &self.t;
        cv.fill(r, 10.0, t.hover.mix(h, t.glass_b));
        cv.border(r, 10.0, 1.0, t.stroke_hi.mix(h, t.stroke));
        let c = t.fg.mix(h, t.fg2);
        cv.icon(icon, &Rect::new(r.x + 12.0, r.cy() - 7.5, 15.0, 15.0), c, 2.0, false);
        cv.text(label, &BODY, r.x + 33.0, r.cy() - BODY.line / 2.0, r.w, c);
        cv.restore();
    }

    /// `.primary` sans icône.
    pub(super) fn primary_text(&mut self, cv: &mut Canvas, act: Act, label: &str, r: &Rect) {
        let (h, p) = (self.hover(&act), self.press(&act));
        self.button(cv, act, r);
        cv.save();
        cv.scale_at(p, p, r.cx(), r.cy());
        let (a, k) = (self.t.accent, lerp(1.0, 1.08, h));
        cv.shadow(r, 10.0, &[shadow(6.0, 16.0, -7.0, a)]);
        cv.fill(r, 10.0, linear(*r, 180.0, bright(a.mix(0.88, Color::WHITE), k), bright(a, k)));
        cv.shadow(r, 10.0, &[inset(1.0, 0.0, Color::WHITE.fade(0.35))]);
        cv.text_in(label, &text(13.0, 600), r, Color::WHITE);
        cv.restore();
    }

    // -------------------------------------------------------------- état vide

    fn empty_chat(&mut self, cv: &mut Canvas, r: &Rect) -> f32 {
        let p = self.anim(self.entered.max(self.mark(key("chat-empty", 0))), 0.0, 700.0);
        let st = SMALL;
        let widths: Vec<f32> = SUGGEST.iter().map(|s| cv.width(s, &st) + 26.0).collect();
        // .suggest : lignes centrées de 520 px au plus
        let max = r.w.min(520.0);
        let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
        let mut w = 0.0;
        for (i, bw) in widths.iter().enumerate() {
            let row = rows.last_mut().unwrap_or_else(|| unreachable!());
            if !row.is_empty() && w + 7.0 + bw > max {
                rows.push(vec![i]);
                w = *bw;
            } else {
                w += if row.is_empty() { *bw } else { 7.0 + bw };
                row.push(i);
            }
        }
        let h = 58.0 + 14.0 + 23.4 + 4.0 + 18.85 + 14.0 + rows.len() as f32 * 37.0 - 7.0;
        // .empty-chat : centré dans la place visible, retrait 10 px en haut, 20 px en bas
        let avail = r.h - 22.0;
        let mut y = r.y + 10.0 + ((avail - 30.0 - h) / 2.0).max(0.0);
        let g = self.fx(cv, r, Ease::Smooth.at(p), 1.0, 0.0, lerp(10.0, 0.0, Ease::Smooth.at(p)));
        let orb = Rect::new(r.cx() - 29.0, y, 58.0, 58.0);
        self.orb_body(cv, &orb, (12.0, 40.0, -4.0), (9000.0, 7000.0));
        self.soon(33.0);
        y += 72.0;
        let (fg, fg2) = (self.t.fg, self.t.fg2);
        cv.text_in("Que puis-je faire pour toi ?", &display(18.0, 650, 23.4).spaced(-0.3), &Rect::new(r.x, y, r.w, 23.4), fg);
        y += 27.4;
        cv.text_in("Pose une question, ou demande-moi de te rappeler quelque chose.", &BODY, &Rect::new(r.x, y, r.w, 18.85), fg2);
        y += 32.85;
        for row in rows {
            let total: f32 = row.iter().map(|&i| widths[i]).sum::<f32>() + 7.0 * (row.len() as f32 - 1.0);
            let mut x = r.cx() - total / 2.0;
            for i in row {
                let b = Rect::new(x, y, widths[i], 30.0);
                let act = Act::Suggest(i);
                let (h, pr) = (self.hover(&act), self.press(&act));
                let pop = Ease::Spring.at(self.anim(self.entered, 100.0 + 80.0 * i as f64, 500.0));
                self.button(cv, act, &b);
                let g = self.fx(cv, &b, pop.min(1.0), lerp(0.9, 1.0, pop) * pr, 0.0, 0.0);
                let t = &self.t;
                cv.fill(&b, 15.0, t.hover.mix(h, t.glass_b));
                cv.border(&b, 15.0, 1.0, t.accent.fade(0.6).mix(h, t.stroke));
                cv.text_in(SUGGEST[i], &st, &b, t.fg.mix(h, t.fg2));
                self.fx_end(cv, g);
                x += widths[i] + 7.0;
            }
            y += 37.0;
        }
        self.fx_end(cv, g);
        avail.max(h + 30.0)
    }

    // -------------------------------------------------------------- messages

    /// Dessine un groupe à `y` ; renvoie sa hauteur.
    fn group(&mut self, cv: &mut Canvas, r: &Rect, y: f32, i: usize, g: &Group, results: &HashMap<String, Value>) -> f32 {
        // msgIn : seulement pour les messages arrivés pendant qu'on regarde
        let k = key("msg-in", i);
        if i >= self.chat_seen && !self.marks.contains_key(&k) {
            self.marks.insert(k, self.now);
        }
        let p = Ease::Smooth.at(self.anim(self.mark(k), 0.0, 500.0));
        let probe = Rect::new(r.x, y, r.w, 10.0);
        let gr = self.fx(cv, &probe, p, 1.0, 0.0, lerp(10.0, 0.0, p));
        let h = match g {
            Group::User { text, files } => self.bubble(cv, r, y, text, files),
            Group::Bot { from, to, via, live } => {
                let blocks = self.group_blocks(*from, *to, *live);
                self.answer(cv, r, y, i, &blocks, via, *live, results)
            }
        };
        self.fx_end(cv, gr);
        h
    }

    fn bubble(&mut self, cv: &mut Canvas, r: &Rect, y: f32, txt: &str, files: &[String]) -> f32 {
        let max = r.w * 0.8 - 26.0;
        let l = cv.layout(txt, &BODY, max, true);
        let tw = l.as_ref().map_or(0.0, |l| l.w);
        let th = l.as_ref().map_or(BODY.line, |l| l.h);
        // .att-sent : pastilles de 26 px, espacées de 5, sur plusieurs lignes au besoin
        let chip = |cv: &mut Canvas, n: &str| (cv.width(n, &SMALL).min(180.0) + 18.0 + 14.0 + 6.0).min(max);
        let mut rows = vec![(0.0f32, Vec::<(usize, f32)>::new())];
        for (k, n) in files.iter().enumerate() {
            let w = chip(cv, n);
            let row = rows.last_mut().unwrap_or_else(|| unreachable!());
            if !row.1.is_empty() && row.0 + 5.0 + w > max {
                rows.push((w, vec![(k, w)]));
            } else {
                row.0 += if row.1.is_empty() { w } else { 5.0 + w };
                row.1.push((k, w));
            }
        }
        let chips_h = if files.is_empty() { 0.0 } else { rows.len() as f32 * 31.0 - 5.0 + 6.0 };
        let cw = rows.iter().map(|r| r.0).fold(tw, f32::max);
        let b = Rect::new(r.right() - cw - 26.0, y, cw + 26.0, th + chips_h + 16.0);
        let a = self.t.accent;
        cv.shadow(&b, 13.0, &[shadow(10.0, 22.0, -12.0, a)]);
        let path = corners(&b, [BUBBLE_RADIUS, BUBBLE_RADIUS, BUBBLE_TAIL, BUBBLE_RADIUS]);
        cv.fill_path(&path, linear(b, 180.0, a.mix(0.88, Color::WHITE), a.mix(0.88, Color::rgba(0, 0, 0, 1.0))));
        cv.clip_path(&b, &path);
        cv.shadow(&b, 13.0, &[inset(1.0, 0.0, Color::WHITE.fade(0.3))]);
        cv.pop();
        let mut cy = b.y + 8.0;
        for (_, row) in &rows {
            let mut x = b.x + 13.0;
            for &(k, w) in row {
                let c = Rect::new(x, cy, w, 26.0);
                cv.fill(&c, 10.0, Color::WHITE.fade(0.16));
                cv.border(&c, 10.0, 1.0, Color::WHITE.fade(0.28));
                cv.icon("file", &Rect::new(c.x + 9.0, c.cy() - 7.0, 14.0, 14.0), Color::WHITE, 2.0, false);
                cv.text(&files[k], &SMALL, c.x + 29.0, c.cy() - SMALL.line / 2.0, w - 38.0, Color::WHITE);
                x += w + 5.0;
            }
            if !row.is_empty() {
                cy += 31.0;
            }
        }
        if !files.is_empty() {
            cy += 1.0;
        }
        if let Some(l) = l {
            cv.draw(&l, b.x + 13.0, cy, Color::WHITE);
        }
        b.h
    }

    /// Réponse d'Aeria : orbe, puis le contenu.
    #[allow(clippy::too_many_arguments)]
    fn answer(
        &mut self, cv: &mut Canvas, r: &Rect, y: f32, gi: usize, blocks: &[Value], via: &Value, live: bool,
        results: &HashMap<String, Value>,
    ) -> f32 {
        let keep = self.hits.len();
        let c = Rect::new(r.x + 34.0, y + 2.0, r.w - 34.0, 0.0);
        let mut f = Flow { y: c.y, pending: 0.0 };
        // Note du secours gratuit
        if let Some(reason) = via["reason"].as_str() {
            let who = match (via["name"].as_str(), via["model"].as_str()) {
                (Some(n), Some(m)) if !m.is_empty() => format!("{n} ({m})"),
                (Some(n), _) => n.into(),
                _ => "le modèle gratuit".into(),
            };
            let reason = reason.trim().trim_end_matches(['.', ' ']);
            let t = format!("Claude indisponible ({reason}) : réponse de {who}");
            let st = text(11.5, 400);
            let y = f.at(2.0);
            cv.icon("sparkles", &Rect::new(c.x, y + (st.line - 13.0) / 2.0, 13.0, 13.0), ORANGE, 2.0, false);
            let l = cv.layout(&t, &st, c.w - 19.0, true);
            let h = l.as_ref().map_or(st.line, |l| l.h);
            if let Some(l) = l {
                cv.draw(&l, c.x + 19.0, y, ORANGE);
            }
            f.end(y + h, 6.0);
        }
        let last = blocks.len().checked_sub(1);
        let mut has_text = false;
        for (bi, b) in blocks.iter().enumerate() {
            let is_last = Some(bi) == last;
            let ty = b["type"].as_str().unwrap_or("");
            let done = b["_complete"] == true;
            match ty {
                "thinking" => self.thinking(cv, &c, &mut f, b, live && is_last && !done, format!("{gi}-{bi}")),
                "text" => {
                    let shown = prompts::strip(b["text"].as_str().unwrap_or(""), live && is_last);
                    if shown.trim().is_empty() {
                        continue;
                    }
                    has_text = true;
                    let y = f.at(0.0);
                    let h = self.md(cv, c.x, y, c.w, &shown, 13.0, self.t.fg, live && is_last);
                    f.end(y + h, 0.0);
                }
                "server_tool_use" => self.search_card(cv, &c, &mut f, b, blocks, live),
                "tool_use" if b["name"] == "WebSearch" => self.search_card(cv, &c, &mut f, b, blocks, live),
                "tool_use" if b["name"] == "Read" => {}
                "tool_use" => {
                    let id = b["id"].as_str().unwrap_or("");
                    self.tool(cv, &c, &mut f, b, results.get(id), live);
                }
                "fallback" => {
                    let t = format!("Réponse poursuivie par {}", b["to"]["model"].as_str().unwrap_or("un autre modèle"));
                    let st = text(11.5, 400);
                    let y = f.at(4.0);
                    // italique : la police n'en a pas besoin pour une ligne aussi discrète
                    cv.text(&t, &st, c.x, y, c.w, self.t.fg3);
                    f.end(y + st.line, 8.0);
                }
                _ => {}
            }
        }
        let lastb = last.map(|i| &blocks[i]);
        let busy = live
            && match lastb {
                None => true,
                Some(l) if l["type"] == "tool_use" => results.contains_key(l["id"].as_str().unwrap_or("")),
                Some(l) => l["_complete"] == true,
            };
        let thinking = lastb.is_some_and(|l| l["type"] == "thinking" && l["_complete"] != true);
        if live && (blocks.is_empty() || busy) && !thinking {
            let y = f.at(0.0);
            self.typing(cv, c.x, y);
            f.end(y + 23.0, 0.0);
        }
        let mut bottom = f.y;
        if !live && has_text {
            let y = f.y + 4.0;
            self.copy_button(cv, Rect::new(c.x, y, 0.0, 24.0), gi);
            bottom = y + 24.0;
        }
        // Orbe de 24 px ; seule la réponse en cours bouge.
        let orb = Rect::new(r.x, y + 1.0, 24.0, 24.0);
        self.orb_body(cv, &orb, (6.0, 18.0, -3.0), if live { (2200.0, 1400.0) } else { (0.0, 0.0) });
        if live {
            self.soon(33.0);
        }
        let all = Rect::new(r.x, y, r.w, bottom - y);
        self.hit(cv, Act::Row(format!("msg{gi}")), &all, Cursor::Arrow);
        // Sous les cartes et les liens du message, qui gardent le clic.
        if let Some(row) = self.hits.pop() {
            self.hits.insert(keep, row);
        }
        bottom - y
    }

    /// `.msg-actions` : visible au survol du message.
    fn copy_button(&mut self, cv: &mut Canvas, at: Rect, gi: usize) {
        let st = text(11.5, 400);
        let w = cv.width("Copier", &st) + 16.0 + 13.0 + 6.0;
        let r = Rect::new(at.x, at.y, w, 24.0);
        let shown = self.is_hover(&Act::Row(format!("msg{gi}")));
        let op = self.on(key("msg-act", gi), shown, 250.0, Ease::Css);
        let act = Act::Copy(gi);
        if op > 0.003 {
            self.button(cv, act.clone(), &r);
        }
        let h = self.hover(&act);
        let g = self.fx(cv, &r, op, 1.0, 0.0, 0.0);
        let t = &self.t;
        cv.fill(&r, 7.0, t.hover.fade(h));
        let c = t.fg.mix(h, t.fg3);
        cv.icon("copy", &Rect::new(r.x + 8.0, r.cy() - 6.5, 13.0, 13.0), c, 2.0, false);
        cv.text("Copier", &st, r.x + 27.0, r.cy() - st.line / 2.0, 60.0, c);
        self.fx_end(cv, g);
    }

    /// `.typing` : trois points qui sautent.
    fn typing(&mut self, cv: &mut Canvas, x: f32, y: f32) {
        for i in 0..3 {
            let p = (self.cycle(1200.0) - 0.15 * i as f32 / 1.2).rem_euclid(1.0);
            // @keyframes dots : sommet à 30 %
            let k = if p < 0.3 { Ease::InOut.at(p / 0.3) } else if p < 1.0 { 1.0 - Ease::InOut.at((p - 0.3) / 0.7) } else { 0.0 };
            let c = Rect::new(x + 2.0 + i as f32 * 11.0, y + 8.0 - 5.0 * k, 7.0, 7.0);
            cv.fill(&c, 3.5, self.t.accent.mix(k, self.t.fg3));
        }
    }

    // -------------------------------------------------------------- Markdown

    /// Paragraphes d'un texte, mis en page pour `w` px (gardés d'une image à l'autre).
    fn paras(&mut self, cv: &mut Canvas, src: &str, w: f32, size: f32) -> Rc<Vec<Para>> {
        let k = key("md", (src, w.to_bits(), size.to_bits()));
        if let Some(p) = self.md_cache.get(&k) {
            return p.clone();
        }
        if self.md_cache.len() > 200 {
            self.md_cache.clear();
        }
        let blocks = markdown::parse(src);
        let mut out = Vec::new();
        for (i, b) in blocks.iter().enumerate() {
            let list = matches!(b.kind, Kind::Bullet | Kind::Number(_));
            let last = list && blocks.get(i + 1).is_none_or(|x| x.first || !matches!(x.kind, Kind::Bullet | Kind::Number(_)));
            let line = size * 1.55;
            if b.kind == Kind::Table {
                let st = text(size - 0.5, 400).line((size - 0.5) * 1.45);
                let (Some(l), Some(t)) = (cv.rich(&[32], &[0], &st, 100.0), table(cv, b, &st, w)) else { continue };
                out.push(Para { kind: b.kind, first: true, last: false, l, links: Vec::new(), code: Vec::new(), len: 0, marker: None, table: Some(t) });
                continue;
            }
            let (st, x) = match b.kind {
                Kind::H(1) => (display(15.5, 650, 15.5 * 1.3), 0.0),
                Kind::H(_) => (display(14.0, 650, 14.0 * 1.3), 0.0),
                Kind::Code => (mono(12.0, 18.0), 26.0),
                Kind::Bullet | Kind::Number(_) => (text(size, 400).line(line), 20.0),
                Kind::Quote => (text(size, 400).line(line), 15.0),
                _ => (text(size, 400).line(line), 0.0),
            };
            let Some(l) = cv.rich(&b.text, &b.style, &st, (w - x).max(20.0)) else { continue };
            let code = code_spans(&b.style);
            let marker = match b.kind {
                Kind::Bullet => cv.layout("•", &st, 100.0, false),
                Kind::Number(k) => cv.layout(&format!("{k}."), &st, 100.0, false),
                _ => None,
            };
            out.push(Para { kind: b.kind, first: b.first, last, l, links: b.links.clone(), code, len: b.text.len(), marker, table: None });
        }
        let p = Rc::new(out);
        self.md_cache.insert(k, p.clone());
        p
    }

    /// `.md` : dessine un texte Markdown ; renvoie sa hauteur. `caret` = curseur de la réponse qui s'écrit.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn md(&mut self, cv: &mut Canvas, x: f32, y: f32, w: f32, src: &str, size: f32, fg: Color, caret: bool) -> f32 {
        let paras = self.paras(cv, src, w, size);
        let (a, t) = (self.t.accent, &self.t);
        let code_bg = if t.dark { Color::rgba(0, 0, 0, 0.3) } else { Color::rgba(255, 255, 255, 0.6) };
        let link = a.mix(0.6, t.fg);
        let mut f = Flow { y, pending: 0.0 };
        let mut end = (x, y, 0.0);
        let mut links = Vec::new();
        for (i, p) in paras.iter().enumerate() {
            let (top, bottom) = margins(p);
            let top = if i == 0 { 0.0 } else { top };
            let top_y = f.at(top);
            let mut py = top_y;
            let mut px = x;
            let h = match p.kind {
                Kind::Rule => {
                    cv.fill(&Rect::new(x, py, w, 1.0), 0.0, t.stroke);
                    1.0
                }
                Kind::Code => {
                    let b = Rect::new(x, py, w, p.l.h + 22.0);
                    cv.fill(&b, 11.0, code_bg);
                    cv.border(&b, 11.0, 1.0, t.stroke);
                    px += 13.0;
                    py += 11.0;
                    b.h
                }
                Kind::Quote => {
                    cv.fill(&Rect::new(x, py, 3.0, p.l.h + 4.0), 0.0, a);
                    px += 15.0;
                    py += 2.0;
                    p.l.h + 4.0
                }
                Kind::Table => {
                    let tb = p.table.as_ref().expect("tableau");
                    let head = tb.rows.first().map_or(0.0, |r| r.0);
                    cv.fill_path(&corners(&Rect::new(x, py, tb.w, head), [8.0, 8.0, 0.0, 0.0]), code_bg);
                    let mut ry = py;
                    for (i, (rh, cells)) in tb.rows.iter().enumerate() {
                        if i > 0 {
                            cv.rule(x, ry, tb.w, t.stroke);
                        }
                        let mut cx = x;
                        for (c, cell) in cells.iter().enumerate() {
                            let room = tb.cols[c] - 2.0 * CELL_X;
                            let dx = match cell.align {
                                Align::Left => 0.0,
                                Align::Center => (room - cell.l.w) / 2.0,
                                Align::Right => room - cell.l.w,
                            };
                            ink(cv, &cell.l, &cell.code, &cell.links, cell.len, cx + CELL_X + dx.max(0.0), ry + CELL_Y, fg, code_bg, link, &mut links);
                            cx += tb.cols[c];
                        }
                        ry += rh;
                    }
                    let mut cx = x;
                    for w in &tb.cols[..tb.cols.len().saturating_sub(1)] {
                        cx += w;
                        cv.fill(&Rect::new(cx, py, 1.0, tb.h), 0.0, t.stroke);
                    }
                    cv.border(&Rect::new(x, py, tb.w, tb.h), 8.0, 1.0, t.stroke);
                    tb.h
                }
                Kind::Bullet | Kind::Number(_) => {
                    px += 20.0;
                    if let Some(m) = &p.marker {
                        let mx = if p.kind == Kind::Bullet { px - 12.0 } else { px - 5.0 - m.w };
                        cv.draw(m, mx, py, a);
                    }
                    p.l.h
                }
                _ => p.l.h,
            };
            if !matches!(p.kind, Kind::Rule | Kind::Table) {
                let c = match p.kind {
                    Kind::Quote => t.fg2,
                    _ => fg,
                };
                ink(cv, &p.l, &p.code, &p.links, p.len, px, py, c, code_bg, link, &mut links);
                let (cx, cy) = p.l.spot(p.len);
                end = (px + cx, py + cy, p.l.line());
            }
            f.end(top_y + h, if i + 1 == paras.len() { 0.0 } else { bottom });
        }
        for (r, url) in links {
            self.hit(cv, Act::Url(url), &r, Cursor::Hand);
        }
        if caret {
            // .md.streaming : petit pavé qui clignote après le dernier caractère
            let on = self.cycle(1000.0) < 0.5;
            let r = Rect::new(end.0 + 3.0, end.1 + (end.2 - 14.0) / 2.0 + 1.0, 7.0, 14.0);
            if on {
                cv.shadow(&r, 2.0, &[glow(8.0, a)]);
                cv.fill(&r, 2.0, a);
            }
        }
        f.y - y
    }

    /// Hauteur qu'aurait `md` pour ce texte, sans le dessiner.
    pub(super) fn md_height(&mut self, cv: &mut Canvas, src: &str, w: f32, size: f32) -> f32 {
        let paras = self.paras(cv, src, w, size);
        let mut f = Flow { y: 0.0, pending: 0.0 };
        for (i, p) in paras.iter().enumerate() {
            let (top, bottom) = margins(p);
            let y = f.at(if i == 0 { 0.0 } else { top });
            f.end(y + para_h(p), if i + 1 == paras.len() { 0.0 } else { bottom });
        }
        f.y
    }

    // -------------------------------------------------------------- réflexion

    fn thinking(&mut self, cv: &mut Canvas, c: &Rect, f: &mut Flow, b: &Value, active: bool, k: String) {
        let txt = b["thinking"].as_str().unwrap_or("").trim().to_string();
        let st = SMALL;
        let fg3 = self.t.fg3;
        if active {
            let y = f.at(0.0);
            // point qui respire, puis « Réflexion… » balayé par la lumière
            let p = self.swing(600.0);
            let d = Rect::centered(c.x + 4.0, y + st.line / 2.0, 8.0 * lerp(1.0, 0.55, p), 8.0 * lerp(1.0, 0.55, p));
            let a = self.t.accent;
            cv.shadow(&d, 4.0, &[glow(10.0, a.fade(lerp(1.0, 0.6, p)))]);
            cv.fill(&d, 4.0, a.fade(lerp(1.0, 0.6, p)));
            let bold = text(12.0, 600);
            let w = cv.width("Réflexion…", &bold);
            let s = 1.5 - 2.0 * self.cycle(1600.0);
            let span = Rect::new(c.x + 15.0 - w * (s + 0.5), y, w * 2.0, st.line);
            let fg = self.t.fg;
            let paint = Paint::Linear(span, 90.0, vec![(0.2 / 2.0, fg3), (0.5, fg), (1.8 / 2.0, fg3)]);
            if let Some(l) = cv.layout("Réflexion…", &bold, 400.0, false) {
                cv.draw(&l, c.x + 15.0, y, paint);
            }
            let mut h = st.line;
            if let Some(line) = txt.lines().filter(|l| !l.trim().is_empty()).last() {
                cv.text(line, &st, c.x, y + st.line + 3.0, c.w, fg3);
                h += 3.0 + st.line;
            }
            f.end(y + h, 8.0);
            return;
        }
        if txt.is_empty() {
            return;
        }
        let y = f.at(0.0);
        let open = self.thoughts.contains(&k);
        let act = Act::Think(k.clone());
        let label = "Raisonnement";
        let lw = cv.width(label, &st);
        let head = Rect::new(c.x, y, 13.0 + 6.0 + lw + 6.0 + 13.0, st.line);
        self.button(cv, act.clone(), &head);
        let h = self.hover(&act);
        let col = self.t.fg.mix(h, fg3);
        cv.icon("sparkles", &Rect::new(c.x, y + (st.line - 13.0) / 2.0, 13.0, 13.0), col, 2.0, false);
        cv.text(label, &st, c.x + 19.0, y, lw + 2.0, col);
        let turn = self.tr(key("think-turn", &k), if open { 180.0 } else { 0.0 }, 300.0, Ease::Smooth);
        let ch = Rect::new(c.x + 25.0 + lw, y + (st.line - 13.0) / 2.0, 13.0, 13.0);
        cv.save();
        cv.rotate_at(turn, ch.cx(), ch.cy());
        cv.icon("chevron", &ch, col, 2.0, false);
        cv.restore();
        let mut bottom = y + st.line;
        if open {
            let by = bottom + 6.0;
            let fg2 = self.t.fg2;
            let bh = self.md(cv, c.x + 13.0, by, c.w - 13.0, &txt, 12.0, fg2, false);
            cv.fill(&Rect::new(c.x, by, 2.0, bh), 0.0, self.t.stroke);
            bottom = by + bh;
        }
        f.end(bottom, 8.0);
    }

    // -------------------------------------------------------------- cartes d'outils

    /// `.tool` : cadre ; renvoie le rectangle du contenu (à droite de l'icône).
    fn tool_frame(&mut self, cv: &mut Canvas, r: &Rect, err: bool, icon: &'static str, top: bool) {
        let t = &self.t;
        cv.fill(r, 12.0, t.glass_b);
        cv.border(r, 12.0, 1.0, if err { Color::rgba(255, 90, 110, 0.45) } else { t.stroke });
        let iy = if top { r.y + 11.0 } else { r.cy() - 8.5 };
        cv.icon(icon, &Rect::new(r.x + 13.0, iy, 17.0, 17.0), if err { BAD } else { t.ink() }, 2.0, false);
    }

    fn ok_mark(&mut self, cv: &mut Canvas, r: &Rect) {
        cv.icon("check", &Rect::new(r.right() - 13.0 - 17.0, r.cy() - 8.5, 17.0, 17.0), GREEN, 2.0, false);
    }

    /// Carte simple : titre et détail sur une ligne.
    #[allow(clippy::too_many_arguments)]
    fn simple_card(&mut self, cv: &mut Canvas, c: &Rect, f: &mut Flow, icon: &'static str, title: &str, detail: &str, err: bool, ok: bool) {
        let y = f.at(6.0);
        let h = 18.0 + 18.85 + if detail.is_empty() { 0.0 } else { 17.4 };
        let r = Rect::new(c.x, y, c.w, h);
        self.tool_frame(cv, &r, err, icon, false);
        let tx = r.x + 13.0 + 17.0 + 10.0;
        let tw = r.right() - tx - 13.0 - if ok { 27.0 } else { 0.0 };
        let (fg, fg2) = (self.t.fg, self.t.fg2);
        cv.text(title, &text(13.0, 700), tx, r.y + 9.0, tw, fg);
        if !detail.is_empty() {
            cv.text(detail, &SMALL, tx, r.y + 9.0 + 18.85, tw, fg2);
        }
        if ok {
            self.ok_mark(cv, &r);
        }
        f.end(r.bottom(), 8.0);
    }

    fn search_card(&mut self, cv: &mut Canvas, c: &Rect, f: &mut Flow, b: &Value, blocks: &[Value], live: bool) {
        let id = b["id"].as_str().unwrap_or("");
        let result = blocks.iter().find(|x| x["type"] == "web_search_tool_result" && x["tool_use_id"] == id);
        let failed = result.is_some_and(|x| !x["content"].is_array());
        let pos = blocks.iter().position(|x| x["id"] == id).unwrap_or(0);
        let done = !live || result.is_some() || (b["type"] == "tool_use" && pos + 1 < blocks.len());
        let n = result.and_then(|x| x["content"].as_array()).map_or(0, Vec::len);
        let title = if failed {
            "Recherche impossible".to_string()
        } else if !done {
            "Recherche sur internet…".into()
        } else if n > 0 {
            format!("Recherche sur internet · {n} résultat{}", plural(n))
        } else {
            "Recherche sur internet".into()
        };
        let q = b["input"]["query"].as_str().unwrap_or("").to_string();
        self.simple_card(cv, c, f, "globe", &title, &q, failed, done && !failed);
    }

    fn tool(&mut self, cv: &mut Canvas, c: &Rect, f: &mut Flow, b: &Value, res: Option<&Value>, live: bool) {
        let inp = obj(&b["input"]);
        let err = res.is_some_and(|r| r["is_error"] == true);
        let state = |ok: &str, pending: &str, bad: &str| match res {
            None => pending.to_string(),
            Some(_) if err => bad.into(),
            Some(_) => ok.into(),
        };
        let id = b["id"].as_str().unwrap_or("").to_string();
        let name = b["name"].as_str().unwrap_or("");
        let icon: &'static str;
        let title: String;
        let mut detail: String;
        match name {
            "create_reminder" => {
                icon = "bell";
                title = state("Rappel créé", "Création du rappel…", "Rappel non créé");
                let due = parse_iso(inp.s("when")).map(|d| fmt_when(d, self.wall));
                detail = [inp.s("text").to_string(), due.unwrap_or_default()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            }
            "create_note" => {
                icon = "note";
                title = state("Note ajoutée", "Ajout de la note…", "Note non ajoutée");
                detail = inp.s("text").into();
            }
            "read_notes" => {
                icon = "note";
                title = state("Notes relues", "Lecture des notes…", "Lecture impossible");
                detail = String::new();
            }
            "propose_note_edit" => return self.edit_card(cv, c, f, &id, res),
            "create_todo" => {
                icon = "todo";
                title = state("Tâche ajoutée", "Ajout de la tâche…", "Tâche non ajoutée");
                detail = format!("{}{}", if inp.b("important") { "★ " } else { "" }, inp.s("text"));
            }
            "complete_todo" => {
                icon = "check";
                title = state("Tâche cochée", "Coche de la tâche…", "Tâche non cochée");
                detail = inp.s("text").into();
            }
            "list_todos" => {
                icon = "todo";
                title = state("To-do consultée", "Consultation de la to-do…", "Consultation impossible");
                detail = String::new();
            }
            "search_files" => {
                icon = "search";
                let files: Vec<Value> = match res {
                    Some(_) if !err => self.chat.found.by.get(&id).and_then(Value::as_array).cloned().unwrap_or_default(),
                    _ => Vec::new(),
                };
                let n = files.len();
                title = state(
                    &if n > 0 { format!("{n} fichier{} trouvé{}", plural(n), plural(n)) } else { "Aucun fichier trouvé".into() },
                    "Recherche de fichiers…",
                    "Recherche impossible",
                );
                let parts = [
                    inp.s("words").to_string(),
                    if inp.s("extension").is_empty() { String::new() } else { format!(".{}", inp.s("extension")) },
                    if inp.s("from").is_empty() { String::new() } else { format!("du {}", inp.s("from")) },
                    if inp.s("to").is_empty() { String::new() } else { format!("au {}", inp.s("to")) },
                ];
                detail = parts.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
                if n > 0 {
                    return self.found_card(cv, c, f, &title, &detail, &files);
                }
            }
            "open_file" => {
                icon = "file";
                title = state("Fichier ouvert", "Ouverture…", "Fichier non ouvert");
                detail = if inp.i("number") > 0 { format!("n° {}", inp.i("number")) } else { String::new() };
            }
            "open_url" => {
                icon = "globe";
                title = state("Page ouverte", "Ouverture de la page…", "Page non ouverte");
                detail = inp.s("url").into();
            }
            "screenshot" => {
                icon = "monitor";
                title = state("Écran regardé", "Capture de l'écran…", "Capture impossible");
                detail = String::new();
                if let (Some(_), false, Some(img)) = (res, err, self.chat.shots.get(&id).cloned()) {
                    return self.shot_card(cv, c, f, &title, img);
                }
            }
            "start_mode" | "run_routine" => {
                icon = "routine";
                title = state("Mode démarré", "Démarrage du mode…", "Mode non démarré");
                detail = inp.s("name").into();
            }
            "stop_mode" => {
                icon = "stop";
                title = state("Mode arrêté", "Arrêt du mode…", "Mode non arrêté");
                detail = String::new();
            }
            _ => {
                icon = "clock";
                title = state("Rappels consultés", "Consultation des rappels…", "Consultation impossible");
                detail = String::new();
            }
        }
        if err {
            if let Some(s) = res.and_then(|r| r["content"].as_str()) {
                detail = s.into();
            }
        }
        if live && res.is_none() && b["_complete"] != true && b["input"].as_object().is_none_or(Map::is_empty) {
            detail.clear();
        }
        self.simple_card(cv, c, f, icon, &title, &detail, err, res.is_some() && !err);
    }

    /// Résultats d'une recherche de fichiers : une ligne cliquable par fichier.
    fn found_card(&mut self, cv: &mut Canvas, c: &Rect, f: &mut Flow, title: &str, detail: &str, files: &[Value]) {
        let y = f.at(6.0);
        let head = 18.85 + if detail.is_empty() { 0.0 } else { 17.4 };
        let h = 18.0 + head + 7.0 + files.len() as f32 * 46.05 - 2.0;
        let r = Rect::new(c.x, y, c.w, h);
        self.tool_frame(cv, &r, false, "search", true);
        let tx = r.x + 40.0;
        let tw = r.right() - tx - 13.0;
        let (fg, fg2, fg3) = (self.t.fg, self.t.fg2, self.t.fg3);
        cv.text(title, &text(13.0, 700), tx, r.y + 9.0, tw, fg);
        if !detail.is_empty() {
            cv.text(detail, &SMALL, tx, r.y + 9.0 + 18.85, tw, fg2);
        }
        let mut ry = r.y + 9.0 + head + 7.0;
        for (i, file) in files.iter().enumerate() {
            let fo = obj(file);
            let path = fo.s("path").to_string();
            let row = Rect::new(tx - 6.0, ry, tw + 12.0, 44.05);
            let act = Act::OpenPath(path.clone());
            let hv = self.hover(&act);
            self.button(cv, act, &row);
            cv.fill(&row, 9.0, self.t.hover.fade(hv));
            let n = Rect::new(row.x + 6.0, row.cy() - 10.0, 20.0, 20.0);
            let a = self.t.accent;
            cv.fill(&n, 6.0, a.mix(hv, self.t.press));
            cv.text_in(&(i + 1).to_string(), &text(11.0, 700), &n, Color::WHITE.mix(hv, fg2));
            let nx = n.right() + 8.0;
            let nw = row.right() - 6.0 - nx;
            cv.text(fo.s("name"), &text(12.5, 600), nx, row.y + 5.0, nw, fg);
            let day = if fo.i("modified") > 0 { fmt_day(fo.i("modified")) } else { String::new() };
            cv.text(&format!("{} · {day}", tools::folder(&path)), &text(11.0, 400), nx, row.y + 5.0 + 18.1, nw, fg3);
            ry += 46.05;
        }
        f.end(r.bottom(), 8.0);
    }

    /// Capture d'écran envoyée à Aeria : miniature dans la carte.
    fn shot_card(&mut self, cv: &mut Canvas, c: &Rect, f: &mut Flow, title: &str, img: crate::gfx::image::Image) {
        let y = f.at(6.0);
        let tx = c.x + 40.0;
        let w = (c.w - 40.0 - 13.0 - 27.0).min(260.0);
        let ih = w * img.h as f32 / img.w.max(1) as f32;
        let r = Rect::new(c.x, y, c.w, 18.0 + 18.85 + 6.0 + ih + 2.0);
        self.tool_frame(cv, &r, false, "monitor", false);
        let fg = self.t.fg;
        cv.text(title, &text(13.0, 700), tx, r.y + 9.0, w, fg);
        let ir = Rect::new(tx, r.y + 9.0 + 18.85 + 6.0, w, ih);
        cv.fill(&ir, 8.0, Paint::Image(img, ir, 1.0));
        cv.border(&ir, 8.0, 1.0, self.t.stroke);
        self.ok_mark(cv, &r);
        f.end(r.bottom(), 8.0);
    }

    /// Modification de note proposée : avant/après, puis Appliquer / Refuser.
    fn edit_card(&mut self, cv: &mut Canvas, c: &Rect, f: &mut Flow, id: &str, res: Option<&Value>) {
        let p = self.chat.review.props.by.get(id).and_then(Value::as_object).cloned();
        let Some(res) = res else {
            return self.simple_card(cv, c, f, "pen", "Relecture de la note…", "", false, false);
        };
        let Some(p) = p.filter(|_| res["is_error"] != true) else {
            let why = res["content"].as_str().unwrap_or("").to_string();
            return self.simple_card(cv, c, f, "pen", "Modification non proposée", &why, true, false);
        };
        let status = p.s("status").to_string();
        let state = match status.as_str() {
            "applied" => "Modification appliquée",
            "refused" => "Modification refusée",
            "stale" => "Proposition périmée",
            _ => "Modification proposée",
        };
        let name = [p.s("newTitle"), p.s("oldTitle")].into_iter().find(|s| !s.is_empty()).unwrap_or("Note sans titre");
        let title = format!("{state} · {name}");
        let y = f.at(6.0);
        let tx = c.x + 40.0;
        let tw = c.right() - tx - 13.0 - if status == "applied" { 27.0 } else { 0.0 };
        let reason = p.s("reason").to_string();
        let why = (!reason.is_empty()).then(|| cv.layout(&reason, &SMALL, tw, true)).flatten();
        let rows = crate::review::rows(&p);
        let st = text(12.0, 400).line(17.4);
        let mut lays = Vec::new();
        for (kind, t) in &rows {
            let s = if *kind == Row::Gap { text(11.0, 400).line(17.4) } else { st };
            lays.push((*kind, cv.layout(t, &s, tw - 10.0 - 24.0, true)));
        }
        let diff_h: f32 = lays.iter().map(|(_, l)| l.as_ref().map_or(17.4, |l| l.h) + 2.0).sum::<f32>() - 1.0;
        let mut h = 18.0 + 18.85;
        if let Some(w) = &why {
            h += 1.0 + w.h;
        }
        if !lays.is_empty() {
            h += 7.0 + diff_h + 10.0 + 2.0;
        }
        if status == "pending" {
            h += 8.0 + 30.0;
        }
        let r = Rect::new(c.x, y, c.w, h);
        let dim = matches!(status.as_str(), "refused" | "stale");
        let g = self.fx(cv, &r, if dim { 0.72 } else { 1.0 }, 1.0, 0.0, 0.0);
        self.tool_frame(cv, &r, false, "pen", true);
        let (fg, fg2, fg3) = (self.t.fg, self.t.fg2, self.t.fg3);
        cv.text(&title, &text(13.0, 700), tx, r.y + 9.0, tw, fg);
        let mut cy = r.y + 9.0 + 18.85;
        if let Some(w) = why {
            cv.draw(&w, tx, cy + 1.0, fg2);
            cy += 1.0 + w.h;
        }
        if !lays.is_empty() {
            cy += 7.0;
            let box_ = Rect::new(tx, cy, tw, diff_h + 12.0);
            cv.fill(&box_, 9.0, self.t.field);
            cv.border(&box_, 9.0, 1.0, self.t.stroke);
            let mut ly = cy + 6.0;
            for (kind, l) in &lays {
                let lh = l.as_ref().map_or(17.4, |l| l.h) + 2.0;
                let line = Rect::new(tx + 5.0, ly, tw - 10.0, lh);
                let (bg, col, sign) = match kind {
                    Row::Add => (Some(Color::rgba(61, 220, 132, 0.14)), fg, Some(("+", GREEN))),
                    Row::Del => (Some(Color::rgba(255, 90, 110, 0.14)), fg2, Some(("−", BAD))),
                    Row::Gap => (None, fg3, None),
                    Row::Same => (None, fg2, None),
                };
                if let Some(bg) = bg {
                    cv.fill(&line, 5.0, bg);
                }
                if let Some((s, sc)) = sign {
                    cv.text(s, &st, line.x + 6.0, ly + 1.0, 12.0, sc);
                }
                if let Some(l) = l {
                    cv.draw(l, line.x + 18.0, ly + 1.0, col);
                    if *kind == Row::Del {
                        // barré : une ligne au milieu de chaque ligne de texte
                        let mut sy = ly + 1.0 + l.line() / 2.0 + 1.0;
                        while sy < ly + 1.0 + l.h {
                            cv.fill(&Rect::new(line.x + 18.0, sy, l.w.min(line.w - 18.0), 1.0), 0.0, BAD.fade(0.6));
                            sy += l.line();
                        }
                    }
                }
                ly += lh + 1.0 - 1.0;
            }
            cy += diff_h + 12.0;
        }
        if status == "pending" {
            cy += 8.0;
            let bst = SMALL;
            let w1 = cv.width("Appliquer", &bst) + 24.0 + 15.0 + 6.0;
            let b1 = Rect::new(tx, cy, w1, 30.0);
            self.primary(cv, Act::NoteEdit(id.into(), true), "check", "Appliquer", &b1, &bst);
            let w2 = cv.width("Refuser", &bst) + 24.0;
            let b2 = Rect::new(b1.right() + 8.0, cy, w2, 30.0);
            let act = Act::NoteEdit(id.into(), false);
            let (hv, pr) = (self.hover(&act), self.press(&act));
            self.button(cv, act, &b2);
            cv.save();
            cv.scale_at(pr, pr, b2.cx(), b2.cy());
            let t = &self.t;
            cv.fill(&b2, 10.0, t.hover.mix(hv, t.glass_b));
            cv.border(&b2, 10.0, 1.0, t.stroke_hi.mix(hv, t.stroke));
            cv.text_in("Refuser", &bst, &b2, t.fg.mix(hv, t.fg2));
            cv.restore();
        }
        if status == "applied" {
            cv.icon("check", &Rect::new(r.right() - 30.0, r.y + 11.0, 17.0, 17.0), GREEN, 2.0, false);
        }
        self.fx_end(cv, g);
        f.end(r.bottom(), 8.0);
    }

    // -------------------------------------------------------------- bas de l'écran

    fn chat_notice(&mut self, cv: &mut Canvas, r: &Rect, y: f32, msg: &str) -> f32 {
        let st = BODY;
        let head = "Oups. ";
        let l = cv.layout(&format!("{head}{msg}"), &st, r.w - 26.0, true);
        let h = l.as_ref().map_or(st.line, |l| l.h) + 22.0;
        let b = Rect::new(r.x, y, r.w, h);
        cv.fill(&b, 12.0, Color::rgba(255, 70, 90, 0.12));
        cv.border(&b, 12.0, 1.0, Color::rgba(255, 90, 110, 0.4));
        if let Some(l) = l {
            let red = if self.t.dark { Color::hex(0xff8b98) } else { Color::hex(0xd0283c) };
            cv.tint(&l, 0, 5, red);
            cv.draw(&l, b.x + 13.0, b.y + 11.0, self.t.fg);
        }
        h
    }

    /// Ce qui manque pour répondre : titre et explication (`updateNoKey`).
    fn no_key(&self) -> Option<(String, String)> {
        let s = &self.m.own;
        let c = &self.chat;
        match s.backend {
            "free" | "chatgpt" => {
                let r = crate::chat::service(s);
                if c.has_key(r) {
                    return None;
                }
                let text = if s.backend == "chatgpt" {
                    "Elle est chiffrée par Windows et ne quitte jamais ton PC, sauf vers l'API d'OpenAI. L'usage est facturé à part de l'abonnement ChatGPT."
                } else {
                    "Elle se crée gratuitement en quelques secondes (lien dans Réglages) et reste chiffrée par Windows."
                };
                Some((format!("Ajoute une clé {}", r.name()), text.into()))
            }
            "pro" => (c.cc.found == Some(false)).then(|| {
                ("Installe Claude Code pour utiliser ton abonnement".into(),
                 "Le mode Abonnement Pro passe par Claude Code, inclus dans Pro. La commande d’installation est dans Réglages.".into())
            }),
            _ => (!c.has_key(crate::chat::prompts::Route::Api)).then(|| {
                ("Ajoute ta clé API Anthropic".into(),
                 "Elle est chiffrée par Windows et ne quitte jamais ton PC, sauf vers l'API de Claude. L'usage est facturé à part.".into())
            }),
        }
    }

    /// `.nokey` : posée au-dessus de `bottom` ; renvoie son haut.
    fn no_key_card(&mut self, cv: &mut Canvas, a: &Rect, bottom: f32, title: &str, body: &str) -> f32 {
        let bw = cv.width("Réglages", &text(13.0, 600)) + 28.0;
        let tw = a.w - 24.0 - 22.0 - 12.0 - 12.0 - bw - 2.0;
        let l = cv.layout(body, &SMALL, tw, true);
        let th = 18.85 + 2.0 + l.as_ref().map_or(SMALL.line, |l| l.h);
        let h = th.max(32.0) + 22.0 + 2.0;
        let r = Rect::new(a.x, bottom - h, a.w, h);
        let pop = Ease::Spring.at(self.anim(self.entered, 0.0, 500.0));
        let g = self.fx(cv, &r, pop.min(1.0), lerp(0.9, 1.0, pop), 0.0, 0.0);
        self.glass(cv, &r, 16.0, key("nokey", 0), None, None);
        let a2 = self.t.accent;
        cv.icon("key", &Rect::new(r.x + 13.0, r.cy() - 11.0, 22.0, 22.0), a2, 2.0, false);
        let tx = r.x + 13.0 + 22.0 + 12.0;
        let ty = r.cy() - th / 2.0;
        let fg = self.t.fg;
        cv.text(title, &text(13.0, 700), tx, ty, tw, fg);
        if let Some(l) = l {
            cv.draw(&l, tx, ty + 18.85 + 2.0, self.t.fg2);
        }
        let b = Rect::new(r.right() - 13.0 - bw, r.cy() - 16.0, bw, 32.0);
        self.primary_text(cv, Act::ChatSettings, "Réglages", &b);
        self.fx_end(cv, g);
        r.y
    }

    /// `.attach-bar` : pastilles des fichiers prêts à partir ; renvoie son haut.
    fn attach_bar(&mut self, cv: &mut Canvas, a: &Rect, bottom: f32) -> f32 {
        let items: Vec<(String, &'static str, Option<crate::gfx::image::Image>)> =
            self.chat.files.iter().map(|f| (f.name.clone(), f.kind.label(), f.thumb.clone())).collect();
        let small = text(10.5, 400);
        let mut widths = Vec::new();
        for (name, meta, thumb) in &items {
            let lead = if thumb.is_some() { 22.0 } else { 14.0 };
            let w = 8.0 + lead + 6.0 + cv.width(name, &SMALL).min(180.0) + 6.0 + cv.width(meta, &small) + 6.0 + 22.0 + 4.0 + 2.0;
            widths.push(w.min(a.w));
        }
        let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
        let mut x = 0.0;
        for (i, w) in widths.iter().enumerate() {
            let row = rows.last_mut().unwrap_or_else(|| unreachable!());
            if !row.is_empty() && x + 6.0 + w > a.w {
                rows.push(vec![i]);
                x = *w;
            } else {
                x += if row.is_empty() { *w } else { 6.0 + w };
                row.push(i);
            }
        }
        let h = rows.len() as f32 * 36.0 - 6.0;
        let mut y = bottom - h;
        let top = y;
        let (fg2, fg3) = (self.t.fg2, self.t.fg3);
        for row in rows {
            let mut x = a.x;
            for i in row {
                let (name, meta, thumb) = &items[i];
                let r = Rect::new(x, y, widths[i], 30.0);
                cv.fill(&r, 10.0, self.t.hover);
                cv.border(&r, 10.0, 1.0, self.t.stroke);
                let mut cx = r.x + 9.0;
                if let Some(img) = thumb {
                    let ir = Rect::new(cx, r.cy() - 11.0, 22.0, 22.0);
                    cv.fill(&ir, 5.0, Paint::Image(img.clone(), ir, 1.0));
                    cx += 28.0;
                } else {
                    cv.icon("file", &Rect::new(cx, r.cy() - 7.0, 14.0, 14.0), fg2, 2.0, false);
                    cx += 20.0;
                }
                let mw = cv.width(meta, &small);
                let nw = (r.right() - 4.0 - 22.0 - 6.0 - mw - 6.0 - cx).max(10.0);
                let used = cv.text(name, &SMALL, cx, r.cy() - SMALL.line / 2.0, nw, fg2);
                cv.text(meta, &small, cx + used + 6.0, r.cy() - small.line / 2.0, mw + 2.0, fg3);
                let xb = Rect::new(r.right() - 4.0 - 22.0, r.cy() - 11.0, 22.0, 22.0);
                let act = Act::Unattach(i);
                let hv = self.hover(&act);
                self.button(cv, act, &xb);
                cv.fill(&xb, 7.0, self.t.press.fade(hv));
                cv.icon("x", &Rect::centered(xb.cx(), xb.cy(), 12.0, 12.0), self.t.fg.mix(hv, fg3), 2.0, false);
                x += widths[i] + 6.0;
            }
            y += 36.0;
        }
        top
    }

    /// `.chat-composer` : trombone, texte, micro, envoyer / arrêter.
    fn composer(&mut self, cv: &mut Canvas, r: &Rect, inner: f32, text_h: f32) {
        let focused = self.focus == Some(MSG);
        let on = self.on(key("composer", 0), focused, 300.0, Ease::Css);
        let a = self.t.accent;
        if on > 0.003 {
            cv.shadow(r, 19.0, &[shadow(0.0, 0.0, 4.0, a.fade(0.16 * on)), shadow(0.0, 30.0, -10.0, a.fade(on))]);
        }
        // Fichiers au-dessus du dock : le champ s'allume comme s'il avait le clavier.
        let on = on.max(self.on(key("composer-drop", 0), self.dropping, 300.0, Ease::Css));
        if on > 0.003 && !focused {
            cv.shadow(r, 19.0, &[shadow(0.0, 0.0, 4.0, a.fade(0.16 * on)), shadow(0.0, 30.0, -10.0, a.fade(on))]);
        }
        let border = a.fade(0.55).mix(on, self.t.stroke);
        self.glass(cv, r, 19.0, key("composer-glass", 0), None, Some(border));
        let by = r.bottom() - 7.0 - 32.0;
        // trombone (marge -8 : il mord sur le retrait)
        let clip = Rect::new(r.x + 7.0, by, 32.0, 32.0);
        self.round_button(cv, Act::Attach, &clip, "paperclip", 17.0);
        let t = Rect::new(clip.right() + 8.0, r.y + 7.0 + 6.0, inner, text_h);
        let f = Rect::new(t.x, r.y + 1.0, t.w, r.h - 2.0);
        self.hit(cv, Act::Focus(MSG), &f, Cursor::Text);
        let view = cv.to_view(&t);
        let colors = (self.t.fg, self.t.fg3, self.t.accent.fade(0.45));
        self.fields[MSG].draw(cv, &t, &INPUT, focused, (view.x, view.y), self.now, colors);
        if focused {
            if let Some(ms) = field::next_blink(self.now - self.fields[MSG].blink) {
                self.soon(ms);
            }
        }
        let send = Rect::new(r.right() - 7.0 - 32.0, by, 32.0, 32.0);
        let mic = Rect::new(send.x - 8.0 - 32.0, by, 32.0, 32.0);
        self.mic_button(cv, MSG, &mic, 17.0);
        self.send_button(cv, &send);
    }

    /// `.attach-btn`, `.mic-btn` : icône ronde, fond au survol.
    fn round_button(&mut self, cv: &mut Canvas, act: Act, r: &Rect, icon: &'static str, size: f32) {
        let (h, p) = (self.hover(&act), self.press(&act));
        self.button(cv, act, r);
        cv.save();
        cv.scale_at(p, p, r.cx(), r.cy());
        cv.fill(r, r.w / 2.0, self.t.hover.fade(h));
        cv.icon(icon, &Rect::centered(r.cx(), r.cy(), size, size), self.t.fg.mix(h, self.t.fg3), 2.0, false);
        cv.restore();
    }

    /// `.send` : flèche, ou carré d'arrêt qui pulse pendant une réponse.
    fn send_button(&mut self, cv: &mut Canvas, r: &Rect) {
        let busy = self.chat.busy();
        let act = Act::Send;
        let (h, p) = (self.hover(&act), self.press(&act));
        self.button(cv, act, r);
        let s = self.on(key("streaming", 0), busy, 450.0, Ease::Spring);
        let fade = self.on(key("streaming-op", 0), busy, 250.0, Ease::Css);
        cv.save();
        cv.scale_at(p, p, r.cx(), r.cy());
        let a = self.t.accent;
        let k = lerp(1.0, 1.1, h);
        if busy {
            // @keyframes pulse : anneau qui s'élargit et s'efface
            let q = self.cycle(1600.0);
            cv.shadow(r, 16.0, &[shadow(0.0, 0.0, 10.0 * q, a.fade(0.5 * (1.0 - q)))]);
        } else {
            cv.shadow(r, 16.0, &[shadow(6.0, 16.0, -6.0, a.fade(1.0 - fade))]);
        }
        let grad = linear(*r, 180.0, bright(a.mix(0.85, Color::WHITE), k).fade(1.0 - fade), bright(a, k).fade(1.0 - fade));
        cv.fill(r, 16.0, self.t.press.fade(fade));
        cv.fill(r, 16.0, grad);
        cv.shadow(r, 16.0, &[inset(1.0, 0.0, Color::WHITE.fade(0.4 * (1.0 - fade)))]);
        let c = Color::WHITE.mix(fade, self.t.fg);
        let ic = Rect::centered(r.cx(), r.cy(), 16.0, 16.0);
        if fade < 0.997 {
            let g = self.fx(cv, &ic, 1.0 - fade, lerp(1.0, 0.3, s.clamp(0.0, 1.5)), 0.0, 0.0);
            cv.rotate_at(90.0 * s, ic.cx(), ic.cy());
            cv.icon("up", &ic, c, 2.0, false);
            self.fx_end(cv, g);
        }
        if fade > 0.003 {
            let g = self.fx(cv, &ic, fade, lerp(0.3, 1.0, s), 0.0, 0.0);
            cv.rotate_at(-90.0 * (1.0 - s), ic.cx(), ic.cy());
            cv.icon("stop", &ic, c, 2.0, true);
            self.fx_end(cv, g);
        }
        cv.restore();
    }
}

/// Pile verticale avec fusion des marges, comme les blocs de la page.
struct Flow {
    y: f32,
    pending: f32,
}

impl Flow {
    /// Haut d'un bloc dont la marge haute est `top`.
    fn at(&mut self, top: f32) -> f32 {
        self.y += self.pending.max(top);
        self.pending = 0.0;
        self.y
    }
    /// Bas du bloc, et sa marge basse.
    fn end(&mut self, bottom: f32, margin: f32) {
        self.y = bottom;
        self.pending = margin;
    }

}

impl Ui {
    /// `.drop-hint` : pilule en haut du panneau tant que des fichiers survolent le dock.
    pub(super) fn drop_hint(&mut self, cv: &mut Canvas) {
        let op = self.on(key("drop-op", 0), self.dropping, 200.0, Ease::Css);
        let k = self.on(key("drop-tf", 0), self.dropping, 350.0, Ease::Spring);
        if op <= 0.003 {
            return;
        }
        const LABEL: &str = "Dépose le fichier pour l’envoyer à Aeria";
        let st = text(13.0, 600);
        let w = cv.width(LABEL, &st) + 32.0 + 24.0 + 2.0;
        let r = Rect::new(self.full_w() / 2.0 - w / 2.0, INSET + BAR_H + 14.0 - 6.0 * (1.0 - k), w, st.line + 20.0);
        let g = self.fx(cv, &r, op, 1.0, 0.0, 0.0);
        let (a, base) = (self.t.accent, Color::hex(0x1a1a24));
        cv.fill(&r, 18.0, linear(r, 180.0, a.mix(0.55, base), a.mix(0.40, base)));
        dashed_capsule(cv, &r.inset(0.5), a.fade(0.7));
        cv.icon("paperclip", &Rect::new(r.x + 17.0, r.cy() - 8.0, 16.0, 16.0), Color::WHITE, 2.0, false);
        cv.text(LABEL, &st, r.x + 41.0, r.cy() - st.line / 2.0, w, Color::WHITE);
        self.fx_end(cv, g);
    }
}

/// Bord en tirets d'une pilule (`border: 1px dashed`).
fn dashed_capsule(cv: &mut Canvas, r: &Rect, c: Color) {
    use std::f32::consts::PI;
    let rad = r.h / 2.0;
    let flat = (r.w - r.h).max(0.0);
    let total = 2.0 * flat + 2.0 * PI * rad;
    let at = |s: f32| -> (f32, f32) {
        let s = s.rem_euclid(total);
        let arc = PI * rad;
        if s < flat {
            (r.x + rad + s, r.y)
        } else if s < flat + arc {
            let t = (s - flat) / rad - PI / 2.0;
            (r.right() - rad + rad * t.cos(), r.cy() + rad * t.sin())
        } else if s < 2.0 * flat + arc {
            (r.right() - rad - (s - flat - arc), r.bottom())
        } else {
            let t = (s - 2.0 * flat - arc) / rad + PI / 2.0;
            (r.x + rad + rad * t.cos(), r.cy() + rad * t.sin())
        }
    };
    let n = (total / 6.0).round().max(1.0);
    let step = total / n;
    let mut segs = Vec::new();
    for i in 0..n as usize {
        let s = i as f32 * step;
        let (p, q, e) = (at(s), at(s + 1.0), at(s + 2.0));
        segs.extend([Seg::Move(p.0, p.1), Seg::Line(q.0, q.1), Seg::Line(e.0, e.1)]);
    }
    cv.stroke_path(&segs, 1.0, c);
}
