//! Outils proposés à Aeria et leur exécution. Le mode Abonnement Pro y arrive par
//! ses lignes d'action. Deux outils répondent plus tard : la recherche de fichiers et la capture d'écran.

use super::{obj, Call, Chat, World};
use crate::clock::{fmt_day, fmt_time, fmt_when, now_ms, parse_iso, DAY_MS};
use crate::model::{fmt_duration, Model, Rec, TimerState};
use crate::review::{Keyed, NOTE_FORMAT};
use crate::ui::Cmd;
use serde_json::{json, Map, Value};

/// Définitions au format de l'API Claude ; `screen` : la capture d'écran est proposée.
pub fn list(screen: bool) -> Vec<Value> {
    let text = include_str!("tools.json").replace("{NOTE_FORMAT}", &serde_json::to_string(NOTE_FORMAT).unwrap().trim_matches('"'));
    let mut v: Vec<Value> = serde_json::from_str(&text).unwrap_or_default();
    v.retain(|t| screen || t["name"] != "screenshot");
    v
}

pub fn repeat_name(r: &str) -> &'static str {
    match r {
        "daily" => "chaque jour",
        "weekdays" => "jours ouvrés",
        "weekly" => "chaque semaine",
        _ => "",
    }
}

/// Adresse http(s) que le navigateur peut ouvrir, ou pourquoi pas.
pub fn web_address(s: &str) -> Result<String, &'static str> {
    let s = s.trim();
    let low = s.to_lowercase();
    let rest = low.strip_prefix("https://").or_else(|| low.strip_prefix("http://"));
    let Some(rest) = rest else {
        let scheme = low.split_once(':').is_some_and(|(p, _)| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric()));
        return Err(if scheme {
            "Seules les adresses http(s) peuvent être ouvertes."
        } else {
            "Adresse invalide : donne une URL complète, en https://."
        });
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() || host.contains(|c: char| c.is_whitespace() || matches!(c, '"' | '<' | '>' | '\\')) {
        return Err("Adresse invalide : donne une URL complète, en https://.");
    }
    let mut out = String::new();
    for c in s.chars().filter(|c| !c.is_control()) {
        match c {
            ' ' => out += "%20",
            '"' => out += "%22",
            '<' => out += "%3C",
            '>' => out += "%3E",
            c => out.push(c),
        }
    }
    Ok(out)
}

impl Chat {
    /// Exécute un outil ; `None` : il répondra plus tard, sous le numéro `id`.
    pub(super) fn exec(&mut self, w: &mut World, c: &Call, id: u64) -> Option<Result<Value, String>> {
        if c.bad {
            return Some(Err("INVALID_JSON : arguments illisibles, renvoie l’appel.".into()));
        }
        let i = &c.input;
        match c.name.as_str() {
            "search_files" => {
                w.cmds.push(Cmd::Search {
                    id,
                    words: i.s("words").into(),
                    ext: i.s("extension").into(),
                    from: i.s("from").into(),
                    to: i.s("to").into(),
                });
                None
            }
            "screenshot" if w.m.own.screen_access => {
                // Claude Code lit l'image lui-même : il lui faut un fichier.
                let file = self.turn.as_ref().is_some_and(|t| t.route == super::Route::Pro);
                w.cmds.push(Cmd::Shot { id, file });
                None
            }
            _ => Some(self.exec_now(w, c).map(Value::String)),
        }
    }

    fn exec_now(&mut self, w: &mut World, c: &Call) -> Result<String, String> {
        let i = &c.input;
        match c.name.as_str() {
            "screenshot" => Err("L'utilisateur n'a pas autorisé la vue de l'écran (Réglages › Aeria).".into()),
            "open_file" => {
                let n = usize::try_from(i.i("number") - 1).ok();
                let f = n.and_then(|n| self.found.last()?.get(n)).ok_or("Ce numéro n'est pas dans la dernière recherche.")?;
                w.cmds.push(Cmd::File(obj(f).s("path").into()));
                Ok(format!("Fichier ouvert : {}.", obj(f).s("name")))
            }
            "open_url" => {
                let url = web_address(i.s("url"))?;
                w.cmds.push(Cmd::Url(url.clone()));
                Ok(format!("Page ouverte dans le navigateur : {url}"))
            }
            "start_mode" | "run_routine" => start_mode(w, i.s("name")),
            "stop_mode" => w.m.stop_mode().map(|n| format!("Mode « {n} » arrêté.")).ok_or("Aucun mode n'est en cours.".into()),
            "timer" => timer(w.m, i),
            "list_reminders" => Ok(list_reminders(w.m)),
            "read_notes" => Ok(self.review.read_notes(w.m, now_ms())),
            "propose_note_edit" => self.review.propose(w.m, i, &c.id),
            "list_todos" => Ok(list_todos(w.m)),
            n => on_lists(w.m, n, i).unwrap_or_else(|| Err(format!("Outil inconnu : {n}"))),
        }
    }
}

/// Outils qui ne touchent qu'aux listes (rappels, tâches, notes) : aussi pour les questions du téléphone.
pub fn on_lists(m: &mut Model, name: &str, i: &Map<String, Value>) -> Option<Result<String, String>> {
    Some(match name {
        "create_reminder" => create_reminder(m, i),
        "create_note" => {
            let text = i.s("text").trim();
            if text.is_empty() {
                return Some(Err("La note est vide.".into()));
            }
            m.add_note_text(text);
            Ok("Note ajoutée au carnet.".into())
        }
        "create_todo" => {
            let Some(id) = m.add_todo(i.s("text")) else { return Some(Err("La tâche est vide.".into())) };
            let star = i.b("important");
            if star {
                m.toggle_star(&id);
            }
            let text = m.todos.iter().find(|t| t.s("id") == id).map_or("", |t| t.s("text"));
            Ok(format!("Tâche ajoutée : « {text} »{}.", if star { " (importante)" } else { "" }))
        }
        "complete_todo" => m
            .complete_todo_text(i.s("text"))
            .map(|t| format!("Tâche cochée : « {t} »."))
            .ok_or("Aucune tâche à faire ne correspond (ou plusieurs) : vérifie avec list_todos.".into()),
        _ => return None,
    })
}

fn start_mode(w: &mut World, name: &str) -> Result<String, String> {
    let Some(id) = w.m.find_mode(name) else {
        let names = w.m.mode_names();
        return Err(if names.is_empty() {
            "L'utilisateur n'a encore créé aucun mode (Réglages › Modes).".into()
        } else {
            format!("Mode introuvable. Modes : {}.", names.join(", "))
        });
    };
    let steps = w.m.start_mode(&id);
    let n = match steps.len() {
        0 => "aucune étape de démarrage".into(),
        1 => "1 étape lancée".into(),
        n => format!("{n} étapes lancées"),
    };
    if !steps.is_empty() {
        w.cmds.push(Cmd::Steps(steps));
    }
    let Some(m) = w.m.mode(&id) else { return Err("Mode introuvable.".into()) };
    let b = Model::behaviors(m);
    let now = if b.is_empty() { String::new() } else { format!(" ; en cours : {}", b.join(", ")) };
    Ok(format!("Mode « {} » démarré ({n}{now}).", m.s("name")))
}

fn timer(m: &mut Model, i: &Map<String, Value>) -> Result<String, String> {
    let state = m.timer.state();
    match i.s("action") {
        "countdown" => {
            let ms = i.i("seconds").saturating_mul(1000);
            if !(1000..=DAY_MS).contains(&ms) {
                return Err("Durée invalide : entre 1 seconde et 24 heures.".into());
            }
            m.timer_countdown(ms);
            Ok(format!("Minuteur lancé : {}, fin à {}.", fmt_duration(ms), fmt_time(now_ms() + ms)))
        }
        "stopwatch" => {
            m.timer_stopwatch();
            Ok("Chronomètre lancé.".into())
        }
        "pause" if state != TimerState::Running => Err("Le minuteur ne tourne pas.".into()),
        "pause" => {
            m.timer_toggle();
            Ok(format!("Minuteur en pause ({}).", m.timer_status().unwrap_or_default()))
        }
        "resume" if state == TimerState::Running => Err("Le minuteur tourne déjà.".into()),
        "resume" if state != TimerState::Paused => Err("Rien à reprendre : aucun minuteur en pause.".into()),
        "resume" => {
            m.timer_toggle();
            Ok(format!("Minuteur repris ({}).", m.timer_status().unwrap_or_default()))
        }
        "stop" => {
            let was = m.timer_status().ok_or("Aucun minuteur en cours.")?;
            m.timer_reset();
            Ok(format!("Minuteur arrêté et remis à zéro (il en était à : {was})."))
        }
        _ => Err("Action inconnue : countdown, stopwatch, pause, resume ou stop.".into()),
    }
}

fn create_reminder(m: &mut Model, i: &Map<String, Value>) -> Result<String, String> {
    let (text, now) = (i.s("text").trim(), now_ms());
    let repeat = if repeat_name(i.s("repeat")).is_empty() { "none" } else { i.s("repeat") };
    if text.is_empty() {
        return Err("Le texte du rappel est vide.".into());
    }
    let due = parse_iso(i.s("when")).ok_or("Date invalide : utilise le format 2026-10-27T16:30.")?;
    if due < now - 60_000 {
        return Err("Cette date est déjà passée.".into());
    }
    m.add_reminder(text, due, repeat);
    let again = if repeat == "none" { String::new() } else { format!(", répété {}", repeat_name(repeat)) };
    Ok(format!("Rappel créé : « {text} » pour {}{again}.", fmt_when(due, now)))
}

fn list_reminders(m: &Model) -> String {
    let now = now_ms();
    let when = |i: usize| (m.reminders[i].s("text"), fmt_when(m.reminders[i].i("due"), now));
    let mut out = Vec::new();
    for i in m.pending() {
        let (text, at) = when(i);
        out.push(format!("- [en attente] {text} (prévu {at})"));
    }
    for i in m.upcoming() {
        let (text, at) = when(i);
        let r = repeat_name(m.reminders[i].s("repeat"));
        out.push(if r.is_empty() { format!("- {text} : {at}") } else { format!("- {text} : {at} ({r})") });
    }
    if out.is_empty() { "Aucun rappel prévu.".into() } else { out.join("\n") }
}

fn list_todos(m: &Model) -> String {
    let open = m.open_todos().into_iter().map(|i| &m.todos[i]);
    let open = open.map(|t| format!("- {}{}", if t.b("star") { "[important] " } else { "" }, t.s("text")));
    let done = m.done_todos().into_iter().take(10).map(|i| format!("- [fait] {}", m.todos[i].s("text")));
    let out: Vec<String> = open.chain(done).collect();
    if out.is_empty() { "La to-do est vide.".into() } else { out.join("\n") }
}

// ------------------------------------------------------------------ fichiers trouvés

/// Dossier lisible : à partir de celui de l'utilisateur (« Downloads », « Documents\Factures »).
pub fn folder(path: &str) -> String {
    let mut p: Vec<&str> = path.split('\\').collect();
    p.pop();
    let home = (1..p.len()).find(|&i| p[i - 1].eq_ignore_ascii_case("users"));
    let rest = home.map_or(String::new(), |i| p[i + 1..].join("\\"));
    if rest.is_empty() { p.join("\\") } else { rest }
}

fn size(n: i64) -> String {
    if n >= 1 << 20 {
        format!("{:.1} Mo", n as f64 / 1_048_576.0).replace('.', ",")
    } else {
        format!("{} Ko", ((n + 512) / 1024).max(1))
    }
}

pub fn describe(files: &[Value]) -> String {
    if files.is_empty() {
        return "Aucun fichier trouvé.".into();
    }
    let row = |(i, f): (usize, &Value)| {
        let f = obj(f);
        let day = if f.i("modified") > 0 { fmt_day(f.i("modified")) } else { String::new() };
        format!("{}. {} — {} — modifié le {day} — {}", i + 1, f.s("name"), folder(f.s("path")), size(f.i("size")))
    };
    files.iter().enumerate().map(row).collect::<Vec<_>>().join("\n")
}

/// Mode Pro : la dernière recherche (moins de 2 h), pour pouvoir ouvrir « le deuxième ».
pub fn found_context(found: &Keyed) -> String {
    let last = found.last().and_then(Value::as_array).filter(|l| !l.is_empty() && now_ms() - found.at < 2 * 3_600_000);
    last.map_or(String::new(), |l| format!("[Dernière recherche de fichiers :\n{}]", describe(l)))
}

/// Résultat de recherche gardé et montré sur la carte.
pub fn file_value(path: &str, modified: i64, size: i64) -> Value {
    json!({"path": path, "name": path.rsplit('\\').next().unwrap_or(path), "modified": modified, "size": size})
}
