//! Modèles d'autres services, par leurs API compatibles OpenAI : Gemini, Groq et OpenAI.
//! La conversation reste au format de Claude et se convertit à chaque requête : les deux peuvent se suivre.

use super::api::said;
use super::prompts::{self, Route};
use super::{content, obj, Chat, Part, Turn, World};
use crate::engine::Ask;
use crate::keys::ANTHROPIC;
use crate::model::{uid, Rec, Settings};
use crate::ui::Cmd;
use serde_json::{json, Map, Value};
use std::cmp::Ordering;

impl Route {
    pub fn name(self) -> &'static str {
        match self {
            Route::Gemini => "Gemini",
            Route::Groq => "Groq",
            Route::OpenAi => "OpenAI",
            _ => "Claude",
        }
    }
    /// Nom de sa clé (`keys::SLOTS`).
    pub fn slot(self) -> &'static str {
        match self {
            Route::Gemini => "gemini",
            Route::Groq => "groq",
            Route::OpenAi => "openai",
            _ => ANTHROPIC,
        }
    }
    /// Page où créer une clé.
    pub fn key_page(self) -> &'static str {
        match self {
            Route::Gemini => "https://aistudio.google.com/apikey",
            Route::Groq => "https://console.groq.com/keys",
            Route::OpenAi => "https://platform.openai.com/api-keys",
            _ => "https://platform.claude.com/settings/keys",
        }
    }
    fn fallback(self) -> &'static str {
        match self {
            Route::Gemini => "gemini-3.8-flash",
            Route::Groq => "openai/gpt-oss-120b",
            _ => "gpt-5-mini",
        }
    }
}

pub fn request(r: Route, id: u64, method: &'static str, path: &str, body: String) -> Cmd {
    let (host, base) = match r {
        Route::Gemini => ("generativelanguage.googleapis.com", "/v1beta/openai/"),
        Route::Groq => ("api.groq.com", "/openai/v1/"),
        _ => ("api.openai.com", "/v1/"),
    };
    let headers = "content-type: application/json\r\n".into();
    Cmd::Http(Ask { id, slot: r.slot(), host, method, path: format!("{base}{path}"), headers, body })
}

// ------------------------------------------------------------------ modèles

pub fn known(r: Route, models: &Map<String, Value>) -> Vec<String> {
    models.get(r.slot()).and_then(Value::as_array).into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect()
}

/// Nombres d'un nom de modèle, pour prendre le plus récent.
fn version(id: &str) -> Vec<f64> {
    id.split(|c: char| !c.is_ascii_digit() && c != '.').filter_map(|p| p.trim_matches('.').parse().ok()).collect()
}

/// Une date comme « 2026-03-05 » dans le nom : version figée, jamais choisie toute seule.
fn dated(id: &str) -> bool {
    let p: Vec<&str> = id.split('-').collect();
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    p.windows(3).any(|w| digits(w[0], 4) && digits(w[1], 2) && digits(w[2], 2))
}

/// Meilleur modèle de discussion de la liste du service.
pub fn auto(r: Route, ids: &[String]) -> String {
    let newest = |keep: &dyn Fn(&str) -> bool| {
        ids.iter().filter(|id| keep(id)).max_by(|a, b| version(a).partial_cmp(&version(b)).unwrap_or(Ordering::Equal)).cloned()
    };
    let none = |id: &str, words: &[&str]| !words.iter().any(|w| id.contains(w));
    let found = match r {
        Route::Gemini => newest(&|id| {
            let odd = ["lite", "image", "tts", "audio", "live", "embed", "exp", "preview"];
            id.starts_with("gemini") && id.contains("flash") && none(id, &odd)
        }),
        Route::Groq if ids.iter().any(|i| i == r.fallback()) => None,
        Route::Groq => newest(&|id| none(id, &["whisper", "tts", "guard", "playai", "compound", "distil", "orpheus"])),
        _ => {
            let odd = ["audio", "realtime", "image", "tts", "transcribe", "search", "codex", "instruct", "chat-latest"];
            let chat = |id: &str| {
                let v = id.strip_prefix("gpt-").unwrap_or("");
                v.starts_with(|c: char| c.is_ascii_digit()) && none(id, &odd) && !dated(id)
            };
            newest(&|id| chat(id) && id.ends_with("-mini")).or_else(|| newest(&chat))
        }
    };
    found.unwrap_or_else(|| r.fallback().into())
}

pub fn current(s: &Settings, r: Route, models: &Map<String, Value>) -> String {
    if s.free_model.is_empty() { auto(r, &known(r, models)) } else { s.free_model.clone() }
}

// ------------------------------------------------------------------ conversion

/// Gemini refuse `additionalProperties` dans les schémas.
fn schema(v: &Value) -> Value {
    match v {
        Value::Array(a) => a.iter().map(schema).collect(),
        Value::Object(m) => {
            Value::Object(m.iter().filter(|(k, _)| *k != "additionalProperties").map(|(k, v)| (k.clone(), schema(v))).collect())
        }
        v => v.clone(),
    }
}

fn picture(c: &Value) -> Value {
    let s = obj(&c["source"]);
    json!({"type": "image_url", "image_url": {"url": format!("data:{};base64,{}", s.s("media_type"), s.s("data"))}})
}

fn convert(s: &Settings, r: Route, messages: &[Value]) -> Vec<Value> {
    let mut out = vec![json!({"role": "system", "content": prompts::system(s, r)})];
    for m in messages {
        let of = |kind: &'static str| content(m).iter().filter(move |c| c["type"] == kind);
        let texts = of("text").filter_map(|c| c["text"].as_str());
        if m["role"] != "user" {
            let text: Vec<String> = texts.map(|t| prompts::strip(t, false).trim().to_string()).filter(|t| !t.is_empty()).collect();
            let call = |c: &Value| {
                let args = if c["input"].is_object() { c["input"].to_string() } else { "{}".into() };
                json!({"id": c["id"], "type": "function", "function": {"name": c["name"], "arguments": args}})
            };
            let calls: Vec<Value> = of("tool_use").map(call).collect();
            if !text.is_empty() || !calls.is_empty() {
                let mut msg = json!({"role": "assistant", "content": text.join("\n\n")});
                if !calls.is_empty() {
                    msg["tool_calls"] = calls.into();
                }
                out.push(msg);
            }
            continue;
        }
        // Une réponse d'outil ne peut pas contenir d'image : elle suit dans un message de l'utilisateur.
        let mut shots = Vec::new();
        for t in of("tool_result") {
            let mut say = |p: &Value| match p["type"].as_str() {
                Some("text") => obj(p).s("text").to_string(),
                Some("image") if r != Route::Groq => {
                    shots.push(picture(p));
                    "(image ci-dessous)".into()
                }
                _ => "[image non transmise]".into(),
            };
            let text = match &t["content"] {
                Value::String(s) => s.clone(),
                Value::Array(parts) => parts.iter().map(&mut say).collect::<Vec<_>>().join("\n"),
                v => v.to_string(),
            };
            out.push(json!({"role": "tool", "tool_call_id": t["tool_use_id"], "content": text}));
        }
        if !shots.is_empty() {
            shots.insert(0, json!({"type": "text", "text": "Capture d’écran demandée (résultat de l’outil screenshot) :"}));
            out.push(json!({"role": "user", "content": shots}));
        }
        let mut text = texts.collect::<Vec<_>>().join("\n");
        let mut images: Vec<Value> = of("image").map(picture).collect();
        if of("document").next().is_some() || (r == Route::Groq && !images.is_empty()) {
            text += "\n[Un fichier joint n’a pas pu être transmis à ce modèle.]";
        }
        if r != Route::Groq && !images.is_empty() {
            images.insert(0, json!({"type": "text", "text": text}));
            out.push(json!({"role": "user", "content": images}));
        } else if !text.is_empty() {
            out.push(json!({"role": "user", "content": text}));
        }
    }
    out
}

pub fn job(s: &Settings, r: Route, id: u64, model: &str, messages: &[Value]) -> Cmd {
    let tool = |t: &Value| {
        let f = json!({"name": t["name"], "description": t["description"], "parameters": schema(&t["input_schema"])});
        json!({"type": "function", "function": f})
    };
    let tools: Vec<Value> = super::tools::list(prompts::sees_screen(s, r)).iter().map(tool).collect();
    let body = json!({"model": model, "stream": true, "messages": convert(s, r, messages), "tools": tools});
    request(r, id, "POST", "chat/completions", body.to_string())
}

// ------------------------------------------------------------------ réponse

pub fn read(t: &mut Turn) {
    while let Some(i) = t.buf.find('\n') {
        let rest = t.buf.split_off(i + 1);
        let line = std::mem::replace(&mut t.buf, rest);
        let Some(data) = line.trim().strip_prefix("data:") else { continue };
        let Ok(ev) = serde_json::from_str::<Value>(data.trim()) else { continue };
        let choice = &ev["choices"][0];
        let d = &choice["delta"];
        if let Some(s) = d["content"].as_str().filter(|s| !s.is_empty()) {
            if t.blocks.is_empty() {
                t.blocks.push(json!({"type": "text", "text": ""}));
            }
            let old = obj(&t.blocks[0]).s("text").to_string();
            t.blocks[0]["text"] = json!(old + s);
        }
        for c in d["tool_calls"].as_array().into_iter().flatten() {
            let k = c["index"].as_u64().map_or(t.calls.len(), |i| i as usize);
            if k > 64 {
                continue;
            }
            while t.calls.len() <= k {
                t.calls.push(Part::default());
            }
            let call = &mut t.calls[k];
            if let Some(id) = c["id"].as_str().filter(|s| !s.is_empty()) {
                call.id = id.into();
            }
            call.name += obj(&c["function"]).s("name");
            call.args += obj(&c["function"]).s("arguments");
        }
        if let Some(f) = choice["finish_reason"].as_str() {
            t.finish = f.into();
        }
    }
}

impl Chat {
    pub(super) fn free_done(&mut self, w: &mut World, cancelled: bool) {
        let Some(t) = &mut self.turn else { return };
        let text = t.blocks.first().map_or("", |b| obj(b).s("text")).trim();
        let mut blocks = Vec::new();
        if !text.is_empty() {
            blocks.push(json!({"type": "text", "text": text}));
        }
        if cancelled {
            return if said(&blocks) { self.answer(w, blocks, true) } else { self.rollback(w, None, false) };
        }
        for c in t.calls.iter().filter(|c| !c.name.is_empty()) {
            // Au format de Claude, avec un identifiant que son API accepte.
            let ok = !c.id.is_empty() && c.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
            let id = if ok { c.id.clone() } else { format!("toolu_free_{}", uid()) };
            let input = serde_json::from_str::<Value>(c.args.trim()).ok().filter(Value::is_object).unwrap_or(json!({}));
            blocks.push(json!({"type": "tool_use", "id": id, "name": c.name, "input": input}));
        }
        if blocks.is_empty() {
            return self.rollback(w, Some("Le modèle gratuit a renvoyé une réponse vide, réessaie.".into()), false);
        }
        self.answer(w, blocks, false);
    }
}

pub fn error_text(r: Route, status: i32, body: &str) -> String {
    let d = super::api::detail(body);
    let or = |t: String| if d.is_empty() { t } else { d.clone() };
    let name = r.name();
    match status {
        -1 if r == Route::OpenAi => "Ajoute une clé OpenAI dans Réglages.".into(),
        -1 => format!("Ajoute une clé gratuite {name} dans Réglages."),
        -2 | 0 => or("Erreur réseau.".into()),
        401 | 403 => format!("Clé {name} invalide ou refusée."),
        429 => format!("Quota de {name} atteint (ou crédit épuisé), réessaie un peu plus tard."),
        404 => format!("Modèle introuvable chez {name} : choisis-en un autre dans Réglages."),
        500.. => format!("{name} est indisponible pour le moment, réessaie."),
        _ => or(format!("Erreur {status}.")),
    }
}
