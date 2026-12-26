//! Mode « Abonnement Pro » : passe par Claude Code, sans outils ; Aeria agit avec des lignes `[[…|…]]` que l'on traduit
//! en appels d'outils.

use super::api::said;
use super::prompts::{self, Route};
use super::{event, obj, Chat, Turn, World};
use crate::model::{uid, Rec, Settings};
use crate::ui::{ClaudeJob, Cmd};
use crate::when::parse_duration;
use serde_json::{json, Value};

pub fn job(s: &Settings, id: u64, session: &str, prompt: String) -> Cmd {
    Cmd::Claude(ClaudeJob {
        id,
        model: s.cc_model,
        effort: s.effort,
        session: session.into(),
        web: s.web_search,
        screen: s.screen_access,
        system: prompts::system(s, Route::Pro),
        prompt,
    })
}

/// Une ligne = un objet JSON.
pub fn read(t: &mut Turn, session: &mut String) {
    while let Some(i) = t.buf.find('\n') {
        let rest = t.buf.split_off(i + 1);
        let line = std::mem::replace(&mut t.buf, rest);
        let Ok(msg) = serde_json::from_str::<Value>(line.trim()) else { continue };
        if let Some(s) = msg["session_id"].as_str().filter(|s| !s.is_empty()) {
            *session = s.into();
        }
        match msg["type"].as_str().unwrap_or("") {
            "stream_event" if msg["event"].is_object() => {
                t.streamed = true;
                event(t, &msg["event"]);
            }
            "assistant" if !t.streamed => {
                for b in super::content(&msg["message"]).iter().filter(|b| b.is_object()) {
                    let mut b = b.clone();
                    b["_complete"] = json!(true);
                    t.blocks.push(b);
                }
            }
            "result" => t.result = Some(msg),
            _ => {}
        }
    }
}

pub(crate) fn error_text(res: Option<&Value>, (exit, err): (i32, String)) -> String {
    let mut text = res.map_or(String::new(), |r| match r["errors"].as_array() {
        Some(a) if obj(r).s("result").is_empty() => a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "),
        _ => obj(r).s("result").into(),
    });
    if text.is_empty() {
        let lines: Vec<&str> = err.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        text = lines[lines.len().saturating_sub(3)..].join(" ");
        if text.is_empty() {
            text = format!("Claude Code s'est arrêté (code {exit}).");
        }
    }
    let low = text.to_lowercase();
    if ["login", "log in", "auth", "credential", "token", "connect"].iter().any(|w| low.contains(w)) {
        let end = if text.trim_end().ends_with(['.', '!', '?']) { "" } else { "." };
        text = format!("{}{end} Clique sur « Se connecter » dans Réglages.", text.trim());
    }
    text
}

/// Une ligne d'action → l'appel d'outil équivalent.
pub(crate) fn to_tool(kind: &str, body: &str) -> (&'static str, Value) {
    let f: Vec<&str> = body.split('|').map(str::trim).collect();
    let at = |i: usize| f.get(i).copied().unwrap_or("");
    let rest = |i: usize| f.get(i..).unwrap_or(&[]).join(" | ");
    let body = body.trim();
    match kind {
        "rappel" => ("create_reminder", json!({"text": rest(2), "when": at(0), "repeat": at(1)})),
        "tache" | "tache!" => ("create_todo", json!({"text": body, "important": kind == "tache!"})),
        "fait" => ("complete_todo", json!({"text": body})),
        "chercher" => ("search_files", json!({"words": at(0), "extension": at(1), "from": at(2), "to": at(3)})),
        "ouvrir" => ("open_file", json!({"number": body.parse::<i64>().unwrap_or(0)})),
        "site" => ("open_url", json!({"url": body})),
        "ecran" => ("screenshot", json!({})),
        "revue" => ("read_notes", json!({})),
        // numéro | raison | titre | contenu, où « \n » est un retour à la ligne (et « \\n » le texte « \n »)
        "modif" => {
            let text = rest(3).replace("\\\\n", "\u{1}").replace("\\n", "\n").replace('\u{1}', "\\\\n");
            ("propose_note_edit", json!({"note": at(0).parse::<i64>().unwrap_or(0), "reason": at(1), "title": at(2), "text": text}))
        }
        "mode" | "routine" => match crate::model::fold(body).as_str() {
            "stop" | "arret" | "arreter" | "fin" => ("stop_mode", json!({})),
            _ => ("start_mode", json!({"name": body})),
        },
        "minuteur" => {
            let what = body.to_lowercase();
            let action = match what.as_str() {
                "chrono" => "stopwatch",
                "pause" => "pause",
                "reprendre" => "resume",
                "stop" => "stop",
                _ => "countdown",
            };
            let seconds = if action == "countdown" { parse_duration(&what) / 1000 } else { 0 };
            ("timer", json!({"action": action, "seconds": seconds}))
        }
        _ => ("create_note", json!({"text": body})),
    }
}

impl Chat {
    pub(super) fn pro_done(&mut self, w: &mut World, cancelled: bool, info: (i32, String)) {
        let Some(t) = &mut self.turn else { return };
        let res = t.result.take();
        let mut blocks: Vec<Value> = t
            .blocks
            .iter()
            .filter_map(|b| match (b["type"].as_str()?, obj(b).s("text"), obj(b).s("thinking")) {
                ("text", s, _) if !s.is_empty() => Some(json!({"type": "text", "text": s})),
                ("thinking", _, s) if !s.is_empty() => Some(json!({"type": "thinking", "thinking": s, "signature": ""})),
                _ => None,
            })
            .collect();
        if cancelled {
            return if said(&blocks) { self.commit(w, blocks, true) } else { self.rollback(w, None, false) };
        }
        let Some(r) = res.as_ref().filter(|r| r["is_error"] != true) else {
            // Quota, connexion… : le modèle gratuit peut prendre le relais.
            return self.rollback(w, Some(error_text(res.as_ref(), info)), true);
        };
        if !said(&blocks) && !obj(r).s("result").is_empty() {
            blocks.push(json!({"type": "text", "text": r["result"]}));
        }
        if blocks.is_empty() {
            return self.rollback(w, Some("Réponse vide, réessaie.".into()), false);
        }
        self.commit(w, blocks, false);
    }

    /// Réponse sans ses lignes d'action, suivie des appels d'outils qu'elles demandent.
    fn commit(&mut self, w: &mut World, blocks: Vec<Value>, last: bool) {
        let (mut out, mut uses) = (Vec::new(), Vec::new());
        for mut b in blocks {
            if let Some(text) = b["text"].as_str() {
                for a in prompts::actions(text) {
                    let (name, input) = to_tool(a.kind, a.body);
                    uses.push(json!({"type": "tool_use", "id": format!("cc_{}", uid()), "name": name, "input": input}));
                }
                let clean = prompts::strip(text, false).trim().to_string();
                if clean.is_empty() {
                    continue;
                }
                b["text"] = json!(clean);
            }
            out.push(b);
        }
        out.extend(uses);
        self.answer(w, out, last);
    }

    /// Ce que Claude Code doit encore voir : capture prise ou notes lues. Vide = la réponse est complète.
    pub(super) fn pro_next(&self) -> String {
        let [.., said, results] = &self.messages[..] else { return String::new() };
        let mut next = Vec::new();
        for r in super::content(results).iter().filter(|r| r["is_error"] != true) {
            let text = obj(r).s("content");
            let name = super::content(said).iter().find(|c| c["id"] == r["tool_use_id"]).map_or("", |c| obj(c).s("name"));
            if name == "screenshot" {
                let file = text.rsplit(' ').next().unwrap_or("");
                next.push(format!(
                    "[Capture d'écran prise : {file}. Lis ce fichier avec l'outil Read, puis réponds à la demande de l'utilisateur. \
Ne prends pas d'autre capture.]"
                ));
            } else if name == "read_notes" {
                next.push(format!(
                    "[Notes de l'utilisateur lues par le dock :\n{text}\n]\nRéponds maintenant à la demande de l'utilisateur d'après ces notes. \
Pour proposer une modification, utilise [[modif|…]]. N'utilise plus [[revue|…]]."
                ));
            }
        }
        next.join("\n")
    }
}
