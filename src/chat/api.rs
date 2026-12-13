//! Mode « Clé API » : API Messages d'Anthropic, réponse au fil de l'eau.

use super::prompts::{self, Route};
use super::{event, obj, Chat, Turn, World};
use crate::engine::Ask;
use crate::keys::ANTHROPIC;
use crate::model::{Rec, Settings};
use crate::ui::Cmd;
use serde_json::{json, Value};

/// Modèles proposés dans les Réglages.
pub const MODELS: [(&str, &str); 3] =
    [("claude-opus-5-5", "Opus 5.5"), ("claude-sonnet-5-5", "Sonnet 5.5"), ("claude-haiku-5-5", "Haiku 5.5")];

/// « auto » : le modèle suit le réglage Qualité.
pub fn model(s: &Settings) -> &str {
    match (s.model.as_str(), s.effort) {
        ("auto", "low") => MODELS[2].0,
        ("auto", "high") => MODELS[0].0,
        ("auto", _) => MODELS[1].0,
        (m, _) => m,
    }
}

pub fn request(id: u64, method: &'static str, path: &str, betas: &str, body: String) -> Cmd {
    let mut headers = String::from("content-type: application/json\r\nanthropic-version: 2026-10-21\r\n");
    if !betas.is_empty() {
        headers += &format!("anthropic-beta: {betas}\r\n");
    }
    Cmd::Http(Ask { id, slot: ANTHROPIC, host: "api.anthropic.com", method, path: path.into(), headers, body })
}

pub fn job(s: &Settings, id: u64, messages: &[Value]) -> Cmd {
    let model = model(s);
    let mut tools = super::tools::list(prompts::sees_screen(s, Route::Api));
    for t in &mut tools {
        t["strict"] = json!(true);
        t["eager_input_streaming"] = json!(true);
    }
    if s.web_search {
        // Outil serveur : l'API cherche elle-même et renvoie les résultats dans le flux.
        tools.push(json!({"type": "web_search_20250305", "name": "web_search", "max_uses": 3}));
    }
    // Sans nos champs à nous (pièces jointes, modèle de secours).
    let messages: Vec<Value> = messages.iter().map(|m| json!({"role": m["role"], "content": m["content"]})).collect();
    let mut body = json!({
        "model": model,
        "max_tokens": 64000,
        "stream": true,
        "thinking": {"type": "adaptive", "display": "summarized"},
        "output_config": {"effort": s.effort},
        "cache_control": {"type": "ephemeral"},
        "system": prompts::system(s, Route::Api),
        "tools": tools,
        "messages": messages,
    });
    let mut betas = "";
    if !model.contains("haiku") {
        // Repli côté serveur si le modèle décline (pas proposé pour Haiku).
        body["fallbacks"] = json!("default");
        betas = "server-side-fallback-2026-07-01";
    }
    request(id, "POST", "/v1/messages", betas, body.to_string())
}

/// Évènements complets du tampon (séparés par une ligne vide).
pub fn read(t: &mut Turn) {
    while let Some(i) = t.buf.find("\n\n") {
        let rest = t.buf.split_off(i + 2);
        let raw = std::mem::replace(&mut t.buf, rest);
        let data: Vec<&str> = raw.lines().filter_map(|l| l.strip_prefix("data:")).map(str::trim_start).collect();
        if let Ok(ev) = serde_json::from_str::<Value>(&data.join("\n")) {
            event(t, &ev);
        }
    }
}

/// Blocs rendus tels quels à l'API, sans nos champs internes. `partial` : réponse arrêtée en route.
fn finals(blocks: &[Value], partial: bool) -> Vec<Value> {
    let mut out = Vec::new();
    for b in blocks.iter().filter(|b| b.is_object()) {
        let kind = obj(b).s("type");
        if partial && b["_complete"] != true {
            if kind == "text" && !obj(b).s("text").is_empty() {
                out.push(json!({"type": "text", "text": b["text"]}));
            }
            continue;
        }
        let tool = matches!(kind, "tool_use" | "server_tool_use" | "web_search_tool_result");
        if (partial && tool) || (kind == "thinking" && obj(b).s("signature").is_empty()) {
            continue;
        }
        let mut clean = obj(b).clone();
        clean.retain(|k, _| !k.starts_with('_'));
        out.push(Value::Object(clean));
    }
    out
}

pub fn said(blocks: &[Value]) -> bool {
    blocks.iter().any(|b| b["type"] == "text" && !obj(b).s("text").trim().is_empty())
}

impl Chat {
    pub(super) fn api_done(&mut self, w: &mut World, cancelled: bool) {
        let Some(t) = &mut self.turn else { return };
        if let Some((kind, message)) = t.error.take() {
            let busy = kind == "overloaded_error";
            let text = match message.as_str() {
                _ if busy => "L'API Claude est surchargée, réessaie.".into(),
                "" => "Erreur pendant la réponse.".into(),
                m => web_hint(&w.m.own, m.into(), m),
            };
            return self.rollback(w, Some(text), busy);
        }
        let blocks = finals(&t.blocks, cancelled);
        if cancelled {
            return if said(&blocks) { self.answer(w, blocks, true) } else { self.rollback(w, None, false) };
        }
        if t.stop == "refusal" {
            let text = format!("Claude a décliné cette demande. {}", t.refusal);
            return self.rollback(w, Some(text.trim_end().into()), false);
        }
        if blocks.is_empty() {
            return self.rollback(w, Some("Réponse vide, réessaie.".into()), false);
        }
        if t.stop == "pause_turn" && t.loops < 8 {
            // Recherche longue : l'API demande de reprendre là où elle s'est arrêtée.
            t.loops += 1;
            self.messages.push(json!({"role": "assistant", "content": blocks}));
            return self.step(w, String::new());
        }
        let over = t.stop != "tool_use";
        self.answer(w, blocks, over);
    }
}

/// Si l'API refuse la recherche sur internet, on dit comment s'en passer.
pub fn web_hint(s: &Settings, message: String, raw: &str) -> String {
    let raw = raw.to_lowercase();
    if s.web_search && ["web_search", "web search", "websearch", "web-search"].iter().any(|x| raw.contains(x)) {
        return message + " Désactive « Chercher sur internet » dans Réglages › Aeria.";
    }
    message
}

/// Message d'erreur contenu dans une réponse, sinon la réponse elle-même.
pub fn detail(body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let v = if v.is_array() { &v[0] } else { &v };
    if v.is_null() { body.into() } else { obj(&v["error"]).s("message").into() }
}

pub fn error_text(status: i32, body: &str) -> String {
    let d = detail(body);
    let or = |t: &str| if d.is_empty() { t.to_string() } else { d.clone() };
    match status {
        -1 => "Aucune clé API enregistrée.".into(),
        -2 | 0 => or("Erreur réseau."),
        401 => "Clé API invalide ou révoquée.".into(),
        403 => "Cette clé n'a pas accès à cette ressource.".into(),
        404 => or("Modèle ou ressource introuvable."),
        429 => "Limite de débit atteinte, réessaie dans un instant.".into(),
        500.. => "L'API Claude est surchargée ou indisponible, réessaie.".into(),
        _ => or(&format!("Erreur {status}.")),
    }
}
