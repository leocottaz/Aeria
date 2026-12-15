//! Conversation : messages gardés au format de l'API Claude, tour en cours, outils.
//! Aucun dessin ni appel réseau ici : les requêtes partent en `Cmd`, leurs réponses reviennent par `wire`.
//! Trois transports : `api` (clé API), `pro` (Claude Code) et `free` (services compatibles OpenAI).

pub mod api;
pub mod attach;
pub mod free;
pub mod markdown;
pub(crate) mod pro;
pub mod prompts;
pub mod tools;

use crate::clock::now_ms;
use crate::gfx::image::Image;
use crate::model::{uid, Model, Rec, Settings};
use crate::review::{Keyed, Review};
use crate::ui::Cmd;
use attach::Attachment;
use prompts::Route;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};

/// Ce que la conversation peut lire et changer dans le dock.
pub struct World<'a> {
    pub m: &'a mut Model,
    pub cmds: &'a mut Vec<Cmd>,
    /// morceau suivi, dit à Aeria
    pub music: Option<String>,
}

/// Réponse d'un transport, au fil de l'eau.
#[derive(Debug)]
pub enum Wire {
    /// lignes complètes
    Lines(String),
    Done { exit: i32, err: String },
    /// statut HTTP, ou -1 pas de clé, -2 réseau, -3 Claude Code introuvable
    Failed(i32, String),
    Cancelled,
}

/// Capture d'écran : l'image pour l'API, ou le fichier que Claude Code lira.
pub struct Shot {
    pub thumb: Image,
    pub data: String,
    pub file: String,
}

struct Call {
    id: String,
    name: String,
    input: Map<String, Value>,
    /// arguments illisibles
    bad: bool,
}

/// Appel d'outil d'un service compatible OpenAI, reçu par morceaux.
#[derive(Default)]
struct Part {
    id: String,
    name: String,
    args: String,
}

pub struct Turn {
    /// requête en cours ; `None` pendant qu'un outil travaille
    pub req: Option<u64>,
    /// outil dont on attend le résultat
    wait: Option<(u64, Call)>,
    route: Route,
    start: usize,
    typed: String,
    files: Vec<Attachment>,
    loops: u32,
    /// blocs reçus ; `Null` = pas encore
    pub blocks: Vec<Value>,
    base: usize,
    stop: String,
    refusal: String,
    error: Option<(String, String)>,
    buf: String,
    pub via: Value,
    finish: String,
    calls: Vec<Part>,
    result: Option<Value>,
    streamed: bool,
    queue: VecDeque<Call>,
    results: Vec<Value>,
    /// réponse arrêtée par l'utilisateur : on finit les outils, sans relancer
    last: bool,
}

#[derive(Clone, PartialEq)]
pub enum Check {
    None,
    Busy,
    Ok(String),
    Bad(String),
}

enum Probe {
    Key,
    /// liste des modèles ; vrai = sans rien montrer
    Models(Route, bool),
}

/// Claude Code sur ce PC ; `found` vide tant qu'on n'a pas regardé.
#[derive(Default)]
pub struct ClaudeCode {
    pub found: Option<bool>,
    pub version: String,
    pub checking: bool,
}

pub struct Chat {
    id: String,
    backend: String,
    created: i64,
    session: String,
    pub messages: Vec<Value>,
    pub turn: Option<Turn>,
    pub notice: Option<String>,
    /// change à chaque modification visible
    pub rev: u64,
    /// fin de chaque clé enregistrée, dans l'ordre de `keys::SLOTS`
    pub keys: [Option<String>; 4],
    pub cc: ClaudeCode,
    pub key_check: Check,
    pub free_check: Check,
    models: Map<String, Value>,
    pub files: Vec<Attachment>,
    pub found: Keyed,
    pub review: Review,
    /// captures montrées dans la conversation : en mémoire seulement, elles montrent l'écran
    pub shots: HashMap<String, Image>,
    pub toast: Option<String>,
    /// texte à remettre dans la saisie
    pub restore: Option<String>,
    seq: u64,
    probes: Vec<(u64, Probe, String)>,
}

pub fn obj(v: &Value) -> &Map<String, Value> {
    static EMPTY: std::sync::OnceLock<Map<String, Value>> = std::sync::OnceLock::new();
    v.as_object().unwrap_or_else(|| EMPTY.get_or_init(Map::new))
}

/// Blocs d'un message.
pub fn content(m: &Value) -> &[Value] {
    m["content"].as_array().map_or(&[], Vec::as_slice)
}

/// Service qui répond quand ce n'est pas Claude.
pub fn service(s: &Settings) -> Route {
    match (s.backend, s.free_service) {
        ("chatgpt", _) => Route::OpenAi,
        (_, "groq") => Route::Groq,
        _ => Route::Gemini,
    }
}

impl Chat {
    pub fn load(m: &Model) -> Chat {
        let convo = m.load_key("convo").unwrap_or(Value::Null);
        let c = obj(&convo);
        let models = m.load_key("freeModels");
        let mut chat = Chat {
            id: uid(),
            backend: m.own.backend.into(),
            created: now_ms(),
            session: String::new(),
            messages: Vec::new(),
            turn: None,
            notice: None,
            rev: 1,
            keys: Default::default(),
            cc: ClaudeCode::default(),
            key_check: Check::None,
            free_check: Check::None,
            models: models.as_ref().map_or(Map::new(), |v| obj(v).clone()),
            files: Vec::new(),
            found: Keyed::read(m.load_key("found")),
            review: Review::load(m),
            shots: HashMap::new(),
            toast: None,
            restore: None,
            seq: 0,
            probes: Vec::new(),
        };
        if !c.s("id").is_empty() {
            chat.id = c.s("id").into();
            // Conversations d'avant les modes de connexion : clé API.
            chat.backend = if c.s("backend").is_empty() { "api" } else { c.s("backend") }.into();
            chat.created = c.i("created");
            chat.session = c.s("ccSession").into();
            let known = |m: &&Value| matches!(m["role"].as_str(), Some("user" | "assistant")) && m["content"].is_array();
            chat.messages = convo["messages"].as_array().map_or(Vec::new(), |a| a.iter().filter(known).cloned().collect());
        }
        chat.read_keys(m);
        chat
    }

    pub fn read_keys(&mut self, m: &Model) {
        self.keys = crate::keys::SLOTS.map(|s| crate::keys::hint(m.keys_dir(), s));
        self.rev += 1;
    }
    /// Fin de la clé enregistrée pour ce chemin.
    pub fn key_hint(&self, r: Route) -> Option<&str> {
        let i = crate::keys::SLOTS.iter().position(|s| *s == r.slot())?;
        self.keys[i].as_deref()
    }
    pub fn has_key(&self, r: Route) -> bool {
        self.key_hint(r).is_some()
    }
    pub fn busy(&self) -> bool {
        self.turn.is_some()
    }
    fn next_id(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    fn reset(&mut self, backend: &str) {
        (self.id, self.backend, self.created) = (uid(), backend.into(), now_ms());
        self.session.clear();
        self.messages.clear();
        self.shots.clear();
        self.notice = None;
        self.rev += 1;
    }
    /// Nouvelle conversation ; refusée pendant une réponse.
    pub fn clear(&mut self, w: &mut World) -> bool {
        if self.busy() {
            return false;
        }
        self.reset(w.m.own.backend);
        self.save(w.m);
        true
    }

    /// Enregistre la conversation sans ce qui est trop lourd ou trop personnel pour le disque : images, PDF, captures
    /// d'écran, résultats bruts des recherches sur internet.
    fn save(&self, m: &Model) {
        let messages: Vec<Value> = self.messages.iter().map(slim).collect();
        let mut v = json!({"id": self.id, "backend": self.backend, "messages": messages, "created": self.created});
        if !self.session.is_empty() {
            v["ccSession"] = json!(self.session);
        }
        m.save_key("convo", &v);
    }

    // ---------------------------------------------------------- envoi

    /// Claude ne peut pas répondre : le modèle gratuit peut-il prendre le relais ?
    fn can_fall_back(&self, s: &Settings) -> bool {
        matches!(s.backend, "pro" | "api") && s.free_fallback && self.has_key(service(s))
    }

    /// Il manque de quoi répondre : Claude Code, ou la clé du service choisi.
    pub fn missing(&self, s: &Settings) -> bool {
        match s.backend {
            "pro" => self.cc.found == Some(false),
            "api" => !self.has_key(Route::Api),
            _ => !self.has_key(service(s)),
        }
    }

    pub fn send(&mut self, w: &mut World, typed: &str) {
        let text = match typed.trim() {
            "" if self.files.is_empty() => return,
            "" if self.files.len() > 1 => "Regarde ces fichiers.".to_string(),
            "" => "Regarde ce fichier.".to_string(),
            t => t.to_string(),
        };
        if self.busy() {
            self.restore = Some(typed.into());
            return;
        }
        let s = w.m.own.clone();
        let direct = matches!(s.backend, "free" | "chatgpt");
        let mut reason = "";
        if self.missing(&s) {
            let (toast, why) = match s.backend {
                "pro" => ("Installe d’abord Claude Code", "Claude Code n’est pas installé"),
                "api" => ("Ajoute d’abord ta clé API", "aucune clé API"),
                _ => ("Ajoute d’abord une clé", ""),
            };
            if direct || !self.can_fall_back(&s) {
                (self.toast, self.restore) = (Some(toast.into()), Some(typed.into()));
                return;
            }
            reason = why;
        }
        let route = match s.backend {
            _ if !reason.is_empty() || direct => service(&s),
            "pro" => Route::Pro,
            _ => Route::Api,
        };
        if let Some(why) = attach::unsupported(&self.files, route) {
            (self.toast, self.restore) = (Some(why.into()), Some(typed.into()));
            return;
        }
        if self.backend != s.backend {
            if !self.messages.is_empty() {
                self.toast = Some("Nouvelle conversation (mode de connexion changé)".into());
            }
            self.reset(s.backend);
        }
        self.notice = None;
        let files = std::mem::take(&mut self.files);
        let edits = self.review.context(w.m);
        let ctx = prompts::context(w, edits);
        let blocks = attach::blocks(&files);
        // Le texte de l'utilisateur reste en dernier : c'est lui que la bulle montre.
        let mut parts = vec![json!({"type": "text", "text": ctx})];
        parts.extend(blocks.iter().cloned());
        parts.push(json!({"type": "text", "text": text}));
        let mut msg = json!({"role": "user", "content": parts});
        if !files.is_empty() {
            msg["files"] = files.iter().map(|f| json!({"name": f.name, "kind": f.kind.id(), "size": f.size})).collect();
        }
        let start = self.messages.len();
        self.messages.push(msg);
        self.turn = Some(Turn {
            req: None,
            wait: None,
            route,
            start,
            typed: typed.trim().into(),
            files,
            loops: 0,
            blocks: Vec::new(),
            base: 0,
            stop: String::new(),
            refusal: String::new(),
            error: None,
            buf: String::new(),
            via: if reason.is_empty() { Value::Null } else { json!({"reason": reason}) },
            finish: String::new(),
            calls: Vec::new(),
            result: None,
            streamed: false,
            queue: VecDeque::new(),
            results: Vec::new(),
            last: false,
        });
        let prompt = if route == Route::Pro {
            // En mode Pro, les pièces jointes ne sont que du texte (voir `attach::unsupported`).
            let found = tools::found_context(&self.found);
            let head = [ctx, prompts::lists(w), found].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\n");
            let texts = blocks.iter().filter_map(|b| b["text"].as_str()).map(|t| format!("{t}\n\n")).collect::<String>();
            format!("{head}\n\n{texts}{text}")
        } else {
            String::new()
        };
        self.step(w, prompt);
    }

    /// Envoie la conversation (ou `prompt`, pour Claude Code) par le chemin du tour.
    fn step(&mut self, w: &mut World, prompt: String) {
        let req = self.next_id();
        let Some(t) = &mut self.turn else { return };
        t.blocks.clear();
        t.calls.clear();
        t.buf.clear();
        (t.base, t.streamed, t.result, t.error) = (0, false, None, None);
        (t.stop, t.refusal, t.finish) = Default::default();
        t.req = Some(req);
        let s = &w.m.own;
        let cmd = match t.route {
            Route::Pro => pro::job(s, req, &self.session, prompt),
            Route::Api => api::job(s, req, &self.messages),
            r => {
                let model = free::current(s, r, &self.models);
                let mut via = obj(&t.via).clone();
                via.insert("name".into(), json!(r.name()));
                via.insert("model".into(), json!(model));
                t.via = Value::Object(via);
                free::job(s, r, req, &model, &self.messages)
            }
        };
        w.cmds.push(cmd);
        self.rev += 1;
    }

    /// Bouton Arrêter.
    pub fn cancel(&mut self, w: &mut World) {
        let Some(t) = &mut self.turn else { return };
        if let Some(id) = t.req {
            w.cmds.push(Cmd::Cancel(id));
            return;
        }
        // Un outil travaille : sa réponse n'est plus attendue, et chaque appel doit garder un résultat.
        t.last = true;
        let left = t.wait.take().map(|w| w.1).into_iter().chain(t.queue.drain(..)).collect::<Vec<_>>();
        for c in left {
            t.results.push(json!({"type": "tool_result", "tool_use_id": c.id, "content": "Arrêté par l'utilisateur.", "is_error": true}));
        }
        self.pump(w);
    }

    /// Le tour a échoué : l'historique revient à son état d'avant et le texte retourne dans la saisie, sauf si un
    /// modèle gratuit peut répondre à la place (`relay` : l'échec vient de Claude lui-même).
    fn rollback(&mut self, w: &mut World, message: Option<String>, relay: bool) {
        let can = relay && self.can_fall_back(&w.m.own);
        let Some(mut t) = self.turn.take() else { return };
        if can && matches!(t.route, Route::Pro | Route::Api) {
            self.messages.truncate(t.start + 1);
            self.notice = None;
            (t.loops, t.route) = (0, service(&w.m.own));
            t.via = json!({"reason": message.unwrap_or("erreur".into())});
            self.turn = Some(t);
            self.step(w, String::new());
            return;
        }
        self.messages.truncate(t.start);
        self.restore = Some(t.typed);
        if self.files.is_empty() {
            self.files = t.files;
        }
        self.notice = message;
        self.end(w);
    }

    fn end(&mut self, w: &mut World) {
        self.turn = None;
        self.save(w.m);
        self.rev += 1;
    }

    // ---------------------------------------------------------- réponse

    pub fn wire(&mut self, w: &mut World, id: u64, n: Wire) {
        if let Some(i) = self.probes.iter().position(|p| p.0 == id) {
            return self.probed(w, i, n);
        }
        let Some(t) = self.turn.as_mut().filter(|t| t.req == Some(id)) else { return };
        let route = t.route;
        match n {
            Wire::Lines(l) => {
                t.buf += &l.replace("\r\n", "\n");
                match route {
                    Route::Api => api::read(t),
                    Route::Pro => pro::read(t, &mut self.session),
                    _ => free::read(t),
                }
                self.rev += 1;
            }
            Wire::Failed(status, body) => {
                t.req = None;
                if matches!(route, Route::Pro | Route::Api) {
                    // Pas pour une panne de réseau : le modèle gratuit serait lui aussi injoignable.
                    let down = matches!(status, -1 | -3 | 401 | 403 | 429 | 500..);
                    self.rollback(w, Some(api::web_hint(&w.m.own, api::error_text(status, &body), &body)), down);
                } else {
                    self.rollback(w, Some(free::error_text(route, status, &body)), false);
                }
            }
            end => {
                let (cancelled, info) = match end {
                    Wire::Done { exit, err } => (false, (exit, err)),
                    _ => (true, (0, String::new())),
                };
                t.req = None;
                match route {
                    Route::Api => self.api_done(w, cancelled),
                    Route::Pro => self.pro_done(w, cancelled, info),
                    _ => self.free_done(w, cancelled),
                }
            }
        }
    }

    /// Enregistre la réponse dans la conversation puis exécute ses outils.
    fn answer(&mut self, w: &mut World, blocks: Vec<Value>, last: bool) {
        let Some(t) = &mut self.turn else { return };
        t.last = last;
        t.queue = blocks
            .iter()
            .filter(|b| b["type"] == "tool_use")
            .map(|b| {
                let bad = t.blocks.iter().any(|x| x["id"] == b["id"] && x["_invalid"] == true);
                Call { id: obj(b).s("id").into(), name: obj(b).s("name").into(), input: obj(&b["input"]).clone(), bad }
            })
            .collect();
        t.results.clear();
        t.blocks.clear();
        let mut msg = json!({"role": "assistant", "content": blocks});
        if !t.via.is_null() {
            msg["via"] = t.via.clone();
        }
        self.messages.push(msg);
        self.rev += 1;
        self.pump(w);
    }

    /// Exécute les outils en attente, puis relance Claude avec leurs résultats ou termine le tour.
    fn pump(&mut self, w: &mut World) {
        while let Some(c) = self.turn.as_mut().and_then(|t| t.queue.pop_front()) {
            let id = self.next_id();
            match self.exec(w, &c, id) {
                Some(r) => self.result(&c, r),
                None => {
                    if let Some(t) = &mut self.turn {
                        t.wait = Some((id, c));
                    }
                    return;
                }
            }
        }
        let Some(t) = &mut self.turn else { return };
        let results = std::mem::take(&mut t.results);
        let (pro, none) = (t.route == Route::Pro, results.is_empty());
        let spent = t.last || t.loops >= if pro { 3 } else { 8 };
        let long = t.finish == "length" || t.stop == "max_tokens";
        t.loops += 1;
        if !none {
            self.messages.push(json!({"role": "user", "content": results}));
        }
        let next = if pro && !none { self.pro_next() } else { String::new() };
        if none || spent || (pro && next.is_empty()) {
            if long {
                self.toast = Some("Réponse tronquée (longueur maximale)".into());
            }
            return self.end(w);
        }
        self.save(w.m);
        self.step(w, next);
    }

    fn result(&mut self, c: &Call, r: Result<Value, String>) {
        let Some(t) = &mut self.turn else { return };
        t.results.push(match r {
            Ok(v) => json!({"type": "tool_result", "tool_use_id": c.id, "content": v}),
            Err(e) => json!({"type": "tool_result", "tool_use_id": c.id, "content": e, "is_error": true}),
        });
        self.rev += 1;
    }

    /// L'outil attendu a répondu : son appel, si c'est bien lui.
    fn waited(&mut self, id: u64) -> Option<Call> {
        let t = self.turn.as_mut()?;
        if t.wait.as_ref()?.0 != id {
            return None;
        }
        t.wait.take().map(|w| w.1)
    }
    pub fn on_found(&mut self, w: &mut World, id: u64, r: Result<Vec<Value>, String>) {
        let Some(c) = self.waited(id) else { return };
        let r = r.map(|files| {
            let text = tools::describe(&files);
            self.found.put(&c.id, Value::Array(files), 20);
            self.found.at = now_ms();
            w.m.save_key("found", &self.found.json());
            json!(text)
        });
        self.result(&c, r);
        self.pump(w);
    }
    pub fn on_shot(&mut self, w: &mut World, id: u64, r: Result<Shot, String>) {
        let Some(c) = self.waited(id) else { return };
        let r = r.map(|s| {
            self.shots.insert(c.id.clone(), s.thumb);
            if !s.file.is_empty() {
                return json!(format!("Capture de l'écran prise : {}", s.file));
            }
            json!([{"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": s.data}},
                {"type": "text", "text": "Capture de l'écran de l'utilisateur (sans le dock)."}])
        });
        self.result(&c, r);
        self.pump(w);
    }

    /// Résultats d'outils du tour, déjà obtenus (leur message n'est pas encore écrit).
    pub fn live_results(&self) -> &[Value] {
        self.turn.as_ref().map_or(&[], |t| &t.results)
    }

    /// Texte de la dernière réponse, pour la commande vocale.
    pub fn answer_text(&self) -> String {
        let asked = |m: &Value| m["role"] == "user" && content(m).iter().any(|c| c["type"] == "text");
        let from = self.messages.iter().rposition(asked).map_or(0, |i| i + 1);
        let said = self.messages[from..].iter().filter(|m| m["role"] == "assistant").flat_map(content);
        let live = self.turn.iter().flat_map(|t| &t.blocks);
        let texts: Vec<&str> = said.chain(live).filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect();
        prompts::strip(&texts.join("\n\n"), self.busy()).trim().into()
    }

    // ---------------------------------------------------------- vérification des clés

    pub fn check_claude(&mut self, w: &mut World) {
        if !self.cc.checking {
            self.cc.checking = true;
            self.rev += 1;
            w.cmds.push(Cmd::ClaudeCheck);
        }
    }
    pub fn claude_found(&mut self, found: bool, version: String) {
        self.cc = ClaudeCode { found: Some(found), version, checking: false };
        self.rev += 1;
    }
    pub fn test_key(&mut self, w: &mut World) {
        let id = self.next_id();
        self.key_check = Check::Busy;
        self.probes.push((id, Probe::Key, String::new()));
        w.cmds.push(api::request(id, "GET", "/v1/models?limit=1", "", String::new()));
    }
    /// Liste des modèles du service : sert aussi à vérifier sa clé.
    pub fn list_models(&mut self, w: &mut World, r: Route, quiet: bool) {
        let id = self.next_id();
        if !quiet {
            self.free_check = Check::Busy;
        }
        self.probes.push((id, Probe::Models(r, quiet), String::new()));
        w.cmds.push(free::request(r, id, "GET", "models", String::new()));
    }
    pub fn known_models(&self, r: Route) -> Vec<String> {
        free::known(r, &self.models)
    }
    pub fn auto_model(&self, r: Route) -> String {
        free::auto(r, &free::known(r, &self.models))
    }

    fn probed(&mut self, w: &mut World, i: usize, n: Wire) {
        if let Wire::Lines(l) = n {
            self.probes[i].2 += &l;
            return;
        }
        let (_, probe, buf) = self.probes.remove(i);
        self.rev += 1;
        match (probe, n) {
            (Probe::Key, Wire::Failed(s, b)) => self.key_check = Check::Bad(api::error_text(s, &b)),
            (Probe::Key, _) => self.key_check = Check::Ok("Clé valide, connexion réussie.".into()),
            (Probe::Models(_, true), Wire::Failed(..)) => {}
            (Probe::Models(r, _), Wire::Failed(s, b)) => self.free_check = Check::Bad(free::error_text(r, s, &b)),
            (Probe::Models(r, quiet), _) => {
                let v: Value = serde_json::from_str(&buf).unwrap_or_default();
                let Some(a) = v["data"].as_array() else {
                    if !quiet {
                        self.free_check = Check::Bad("Liste des modèles illisible.".into());
                    }
                    return;
                };
                let ids: Vec<&str> = a.iter().filter_map(|m| m["id"].as_str()).map(|s| s.trim_start_matches("models/")).collect();
                self.models.insert(r.slot().into(), json!(ids));
                w.m.save_key("freeModels", &Value::Object(self.models.clone()));
                if !quiet {
                    self.free_check = Check::Ok("Clé valide, connexion réussie.".into());
                }
            }
        }
    }
}

/// Évènement du flux de Claude (même forme par l'API et par Claude Code).
fn event(t: &mut Turn, ev: &Value) {
    let at = t.base + ev["index"].as_u64().unwrap_or(0) as usize;
    let add = |b: &mut Value, k: &str, s: &Value| {
        let old = b[k].as_str().unwrap_or("").to_string();
        b[k] = json!(old + s.as_str().unwrap_or(""));
    };
    match ev["type"].as_str().unwrap_or("") {
        "message_start" => t.base = t.blocks.len(),
        "content_block_start" if at < 1000 => {
            if t.blocks.len() <= at {
                t.blocks.resize(at + 1, Value::Null);
            }
            t.blocks[at] = ev["content_block"].clone();
        }
        "content_block_delta" => {
            let Some(b) = t.blocks.get_mut(at).filter(|b| b.is_object()) else { return };
            let d = &ev["delta"];
            match d["type"].as_str().unwrap_or("") {
                "text_delta" => add(b, "text", &d["text"]),
                "thinking_delta" => add(b, "thinking", &d["thinking"]),
                "signature_delta" => add(b, "signature", &d["signature"]),
                "input_json_delta" => add(b, "_json", &d["partial_json"]),
                "citations_delta" => match b["citations"].as_array_mut() {
                    Some(a) => a.push(d["citation"].clone()),
                    None => b["citations"] = json!([d["citation"]]),
                },
                _ => {}
            }
        }
        "content_block_stop" => {
            let Some(b) = t.blocks.get_mut(at).filter(|b| b.is_object()) else { return };
            if matches!(b["type"].as_str(), Some("tool_use" | "server_tool_use")) {
                let raw = b["_json"].as_str().unwrap_or("").trim().to_string();
                let v = if raw.is_empty() { Some(json!({})) } else { serde_json::from_str(&raw).ok() };
                if v.is_none() {
                    b["_invalid"] = json!(true);
                }
                b["input"] = v.unwrap_or(json!({}));
            }
            b["_complete"] = json!(true);
        }
        "message_delta" => {
            if let Some(s) = ev["delta"]["stop_reason"].as_str() {
                t.stop = s.into();
            }
            if let Some(s) = ev["delta"]["stop_details"]["explanation"].as_str() {
                t.refusal = s.into();
            }
        }
        "error" => t.error = Some((obj(&ev["error"]).s("type").into(), obj(&ev["error"]).s("message").into())),
        _ => {}
    }
}

/// Version d'un message écrite sur le disque.
fn slim(m: &Value) -> Value {
    let mut m = m.clone();
    let files = m["files"].is_array();
    let user = m["role"] == "user";
    let Some(list) = m["content"].as_array_mut() else { return m };
    if !user {
        list.retain(|c| !matches!(c["type"].as_str(), Some("server_tool_use" | "web_search_tool_result")));
        for c in list.iter_mut().filter_map(Value::as_object_mut) {
            c.remove("citations");
        }
        return m;
    }
    for c in list {
        let image = c["content"].as_array().is_some_and(|a| a.iter().any(|x| x["type"] == "image"));
        let long = c["text"].as_str().filter(|t| files && t.starts_with("<fichier "));
        let long = long.and_then(|t| crate::review::cut(t, 20_000)).map(str::to_string);
        if image {
            c["content"] = json!("[capture d'écran non conservée]");
        } else if files && matches!(c["type"].as_str(), Some("image" | "document")) {
            *c = json!({"type": "text", "text": "[contenu non conservé]"});
        } else if let Some(short) = long {
            c["text"] = json!(format!("{short}\n[…suite non conservée]\n</fichier>"));
        }
    }
    m
}

#[cfg(test)]
mod tests;
