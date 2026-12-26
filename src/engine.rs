//! Réponses de Claude et des autres services, sur des fils de fond : requête HTTPS (clé API) ou Claude Code
//! (abonnement). Dans une instance d'essai rien ne sort du PC : les réponses sont écrites d'avance.

use crate::chat::Wire;
use crate::feed::{Feed, News};
use crate::http::{self, End};
use crate::keys;
use crate::platform::local_dir;
use crate::stop::Stop;
use crate::ui::ClaudeJob;
use std::collections::HashMap;
use std::io::{Read, Write};
#[cfg(windows)]
use std::os::windows::{io::AsRawHandle, process::CommandExt};
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Child;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
#[cfg(windows)]
use windows::{
    core::PCWSTR,
    Win32::Foundation::{CloseHandle, HANDLE},
    Win32::Storage::FileSystem::SearchPathW,
    Win32::System::JobObjects::*,
    Win32::System::Threading::{CREATE_NEW_CONSOLE, CREATE_NO_WINDOW},
};

pub struct Engine {
    feed: Feed,
    keys: PathBuf,
    /// réponses en cours, pour pouvoir les arrêter
    stops: HashMap<u64, Arc<Stop>>,
}

/// Requête à un service ; la clé `slot` est ajoutée au dernier moment.
#[derive(PartialEq, Debug)]
pub struct Ask {
    pub id: u64,
    pub slot: &'static str,
    pub host: &'static str,
    pub method: &'static str,
    pub path: String,
    pub headers: String,
    pub body: String,
}

impl Engine {
    pub fn new(feed: Feed, keys: &Path) -> Engine {
        Engine { feed, keys: keys.into(), stops: HashMap::new() }
    }

    fn start(&mut self, id: u64, work: impl FnOnce(&Stop, &dyn Fn(Wire)) -> Wire + Send + 'static) {
        self.stops.retain(|_, s| Arc::strong_count(s) > 1);
        let stop = Arc::new(Stop::default());
        self.stops.insert(id, stop.clone());
        let feed = self.feed.clone();
        std::thread::spawn(move || {
            let end = work(&stop, &|w| feed.send(News::Wire(id, w)));
            feed.send(News::Wire(id, if stop.asked() { Wire::Cancelled } else { end }));
        });
    }

    pub fn cancel(&mut self, id: u64) {
        if let Some(s) = self.stops.remove(&id) {
            // Tuer Claude Code ou fermer une connexion peut attendre : pas sur le fil de l'interface.
            std::thread::spawn(move || s.now());
        }
    }

    pub fn http(&mut self, a: Ask) {
        let keys = self.keys.clone();
        self.start(a.id, move |stop, on| {
            let Some(mut key) = keys::get(&keys, a.slot) else { return Wire::Failed(-1, String::new()) };
            if crate::store::trial() {
                return demo::http(&a, stop, on);
            }
            let name = if a.slot == keys::ANTHROPIC { "x-api-key: " } else { "authorization: Bearer " };
            let mut headers = format!("{}{name}{key}\r\n", a.headers);
            let end = http::stream(a.host, a.method, &a.path, &headers, a.body.as_bytes(), stop, |l| on(Wire::Lines(l)));
            unsafe {
                keys::wipe(key.as_bytes_mut());
                keys::wipe(headers.as_bytes_mut());
            }
            match end {
                End::Done => Wire::Done { exit: 0, err: String::new() },
                End::Cancelled => Wire::Cancelled,
                End::Status(s, body) => Wire::Failed(s as i32, body),
                End::Network(code) => {
                    let text = format!("Erreur réseau (code {code}). Vérifie ta connexion.");
                    Wire::Failed(-2, serde_json::json!({"error": {"message": text}}).to_string())
                }
            }
        });
    }

    pub fn claude(&mut self, j: ClaudeJob) {
        self.start(j.id, move |stop, on| {
            let Some(exe) = find_claude().filter(|_| !crate::store::live_writing()) else {
                if crate::store::trial() {
                    return demo::claude(&j, stop, on);
                }
                return Wire::Failed(-3, r#"{"error":{"message":"Claude Code est introuvable."}}"#.into());
            };
            let (exit, err) = run(&exe, &arguments(&j), &j.prompt, stop, &mut |l| on(Wire::Lines(l)));
            Wire::Done { exit, err }
        });
    }

    pub fn check(&self) {
        let feed = self.feed.clone();
        std::thread::spawn(move || {
            let Some(exe) = find_claude().filter(|_| !crate::store::live_writing()) else {
                // Essai : on fait comme s'il était installé.
                return feed.send(News::Claude(crate::store::trial(), "2.4.1 (Claude Code)".into()));
            };
            let stop = Arc::new(Stop::default());
            let late = stop.clone();
            std::thread::spawn(move || {
                let end = Instant::now() + Duration::from_secs(20);
                while Arc::strong_count(&late) > 1 && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(200));
                }
                late.now();
            });
            let mut version = String::new();
            run(&exe, &["--version".into()], "", &stop, &mut |l| version += &l);
            feed.send(News::Claude(true, version.trim().into()));
        });
    }
}

/// Ouvre Claude Code dans une console, pour que l'utilisateur s'y connecte.
pub fn login() {
    let Some(exe) = find_claude().filter(|_| !crate::store::trial()) else { return };
    #[cfg(windows)]
    let _ = command(&exe).creation_flags(CREATE_NEW_CONSOLE.0).spawn();
    // Linux : pas de console commune, on essaie les terminaux courants (comme la version C++).
    #[cfg(not(windows))]
    {
        let script = "for t in 'x-terminal-emulator -e' 'gnome-terminal --' 'konsole -e' 'xfce4-terminal -e' 'xterm -e'; do \
set -- $t; if command -v \"$1\" >/dev/null 2>&1; then \"$@\" \"$0\"; exit; fi; done";
        let _ = command(Path::new("sh")).args(["-c", script]).arg(&exe).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    }
}

// ------------------------------------------------------------------ Claude Code

/// `claude.exe` : installateur officiel, winget, puis le `PATH`. Une instance d'essai n'utilise que le faux
/// programme donné par `AERIA_CLAUDE` (`tools/fake-claude`), jamais l'abonnement de l'utilisateur.
fn find_claude() -> Option<PathBuf> {
    if crate::store::trial() && !crate::store::live_writing() {
        return std::env::var_os("AERIA_CLAUDE").map(PathBuf::from);
    }
    #[cfg(not(windows))]
    {
        let home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/bin/claude"));
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut all = home.into_iter().chain(std::env::split_paths(&path).map(|d| d.join("claude")));
        return all.find(|p| p.is_file());
    }
    #[cfg(windows)]
    let known = [("USERPROFILE", ".local\\bin\\claude.exe"), ("LOCALAPPDATA", "Microsoft\\WinGet\\Links\\claude.exe")];
    #[cfg(windows)]
    let found = known.iter().filter_map(|(v, p)| Some(PathBuf::from(std::env::var_os(v)?).join(p))).find(|p| p.is_file());
    #[cfg(windows)]
    use crate::platform::wide;
    #[cfg(windows)]
    found.or_else(|| unsafe {
        let mut buf = [0u16; 1024];
        let n = SearchPathW(PCWSTR::null(), PCWSTR(wide("claude.exe").as_ptr()), PCWSTR::null(), Some(&mut buf), None) as usize;
        (1..buf.len()).contains(&n).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..n])))
    })
}

/// Dossier vide dédié : pas de CLAUDE.md ni de réglages de projet chargés. C'est aussi celui de la version C++ :
/// Claude Code y retrouve ses conversations.
pub fn work_dir() -> PathBuf {
    let dir = local_dir().join("claude-chat");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn command(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    // Sans clé API dans l'environnement : Claude Code doit utiliser le compte connecté (abonnement).
    c.env_remove("ANTHROPIC_API_KEY").env_remove("ANTHROPIC_AUTH_TOKEN").current_dir(work_dir());
    c
}

/// Aucun outil (fichiers, commandes, MCP) : Claude Code sert uniquement à discuter. Deux exceptions voulues par les
/// réglages : chercher sur internet, et lire les captures d'écran du dossier `screens/`.
fn arguments(j: &ClaudeJob) -> Vec<String> {
    let tools = match (j.web, j.screen) {
        (true, true) => "WebSearch,Read",
        (true, false) => "WebSearch",
        (false, true) => "Read",
        _ => "",
    };
    let mut a = vec!["-p", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--tools", tools];
    a.extend(["--disallowedTools", "mcp__*", "--strict-mcp-config", "--disable-slash-commands", "--system-prompt", &j.system]);
    if j.web {
        a.extend(["--allowedTools", "WebSearch"]);
    }
    if j.screen {
        a.extend(["--allowedTools", "Read(./screens/**)"]);
    }
    if !matches!(j.model, "" | "default") {
        a.extend(["--model", j.model]);
    }
    if !j.effort.is_empty() {
        a.extend(["--effort", j.effort]);
    }
    if !j.session.is_empty() {
        a.extend(["--resume", &j.session]);
    }
    a.into_iter().map(str::to_string).collect()
}

/// Le programme et tout ce qu'il lance s'arrêtent avec cet objet, donc aussi si le dock se ferme.
#[cfg(windows)]
fn cage(child: &Child) -> Option<HANDLE> {
    unsafe {
        let job = CreateJobObjectW(None, None).ok()?;
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = size_of_val(&limits) as u32;
        let _ = SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limits as *const _ as _, size);
        let _ = AssignProcessToJobObject(job, HANDLE(child.as_raw_handle()));
        Some(job)
    }
}

/// Lance le programme ; `on` reçoit sa sortie par lignes entières. Renvoie son code et la fin de ses messages d'erreur.
fn run(exe: &Path, args: &[String], input: &str, stop: &Stop, on: &mut dyn FnMut(String)) -> (i32, String) {
    let pipes = |c: &mut Command| {
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        c.creation_flags(CREATE_NO_WINDOW.0);
        // Linux : son propre groupe de processus, pour l'arrêter avec tout ce qu'il a lancé.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(c, 0);
        c.spawn()
    };
    let mut child = match pipes(command(exe).args(args)) {
        Ok(c) => c,
        Err(e) => return (-1, format!("Impossible de lancer Claude Code (code {}).", e.raw_os_error().unwrap_or(0))),
    };
    #[cfg(windows)]
    let job = cage(&child).map(|j| j.0 as isize);
    #[cfg(windows)]
    if let Some(j) = job {
        stop.arm(move || unsafe {
            let _ = TerminateJobObject(HANDLE(j as _), 1);
        });
    }
    #[cfg(unix)]
    {
        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        let pid = child.id() as i32;
        stop.arm(move || unsafe {
            kill(-pid, 9);
        });
    }
    let (stdin, stderr) = (child.stdin.take(), child.stderr.take());
    let mut err = Vec::new();
    std::thread::scope(|s| {
        // Trois tubes lus et écrits en même temps : aucun ne peut bloquer les autres.
        s.spawn(move || stdin.map(|mut i| i.write_all(input.as_bytes())));
        s.spawn(|| stderr.map(|mut e| e.read_to_end(&mut err)));
        let Some(mut out) = child.stdout.take() else { return };
        let (mut part, mut pending) = (vec![0u8; 16 << 10], Vec::new());
        while let Ok(n @ 1..) = out.read(&mut part) {
            pending.extend_from_slice(&part[..n]);
            if let Some(cut) = pending.iter().rposition(|b| *b == b'\n') {
                let rest = pending.split_off(cut + 1);
                on(String::from_utf8_lossy(&std::mem::replace(&mut pending, rest)).into_owned());
            }
        }
        if !pending.is_empty() {
            on(String::from_utf8_lossy(&pending).into_owned() + "\n");
        }
    });
    let exit = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
    stop.disarm();
    #[cfg(windows)]
    if let Some(j) = job {
        unsafe {
            let _ = CloseHandle(HANDLE(j as _));
        }
    }
    let err = String::from_utf8_lossy(&err).into_owned();
    let skip = err.chars().count().saturating_sub(1500);
    (exit, err.chars().skip(skip).collect())
}

/// Un texte rédigé par Haiku, sans outil ni conversation gardée : l'abonnement sert, rien ne reste sur le disque.
pub fn compose(system: &str, prompt: &str, stop: &Stop) -> Result<String, String> {
    let exe = find_claude().ok_or("Claude Code est introuvable : installe-le, ou choisis Groq dans Réglages › Voix.")?;
    let job = ClaudeJob {
        id: 0,
        model: "haiku",
        effort: "low",
        session: String::new(),
        web: false,
        screen: false,
        system: system.into(),
        prompt: String::new(),
    };
    let mut args = arguments(&job);
    args.push("--no-session-persistence".into());
    let mut out = String::new();
    let info = run(&exe, &args, prompt, stop, &mut |l| out += &l);
    composed(&out, info)
}

fn composed(out: &str, info: (i32, String)) -> Result<String, String> {
    let lines = out.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l.trim()).ok());
    let res = lines.filter(|m| m["type"] == "result").last();
    match &res {
        Some(r) if r["stop_reason"] == "max_tokens" => Err("Texte trop long : essaie avec un passage plus court.".into()),
        Some(r) if r["is_error"] != true => Ok(r["result"].as_str().unwrap_or("").into()),
        _ => Err(crate::chat::pro::error_text(res.as_ref(), info)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texte_de_claude_code() {
        let read = |s: &str| composed(s, (1, "panne".into()));
        let ok = "{\"type\":\"system\"}\nbruit\n{\"type\":\"result\",\"is_error\":false,\"result\":\"Bonjour\"}\n";
        assert_eq!(read(ok).unwrap(), "Bonjour");
        assert!(read(r#"{"type":"result","is_error":false,"stop_reason":"max_tokens","result":"Bonj"}"#).is_err());
        assert!(read(r#"{"type":"result","is_error":true,"result":"Not logged in · Please run /login"}"#).unwrap_err().contains("Se connecter"));
        assert_eq!(read("").unwrap_err(), "panne");
    }

    /// Avec le programme de `AERIA_CLAUDE` ; le vrai compte dans le quota.
    #[test]
    #[ignore]
    fn redaction_par_claude_code() {
        let long = "Du coup on a parlé du planning et en faite il faudrai qu'on décale la livraison car il y a encore pas mal de chose a finir.";
        let mail = "Bonjour à tous, je me permets de revenir vers vous au sujet de la sortie de samedi. Comme la météo annonce de \
la pluie toute la journée, on a décidé avec Karim de la reporter au samedi suivant, le 14, toujours à 9 h devant la gare. \
Pensez à prendre un pique-nique et dites-moi avant jeudi si vous venez.";
        let all = [("dis à Paul que j'aurai vingt minutes de retard, ton pro", None), ("plus court et sans fautes", Some(long)), ("résume", Some(mail))];
        // `AERIA_ESSAIS=12` : seulement les cas 1 et 2, pour ménager le quota.
        let only = std::env::var("AERIA_ESSAIS").unwrap_or("012".into());
        for (_, (said, selection)) in all.into_iter().enumerate().filter(|(i, _)| only.contains(&i.to_string())) {
            let t0 = Instant::now();
            let r = crate::write::try_claude(said, selection);
            println!("{:.1} s : {r:?}", t0.elapsed().as_secs_f32());
            assert!(!r.unwrap().is_empty());
        }
    }
}

// ------------------------------------------------------------------ réponses d'essai

/// Conversation fictive : assez variée pour montrer chaque carte de l'écran.
mod demo {
    use super::*;
    use serde_json::{json, Value};

    /// Ce que répondrait Claude Code, d'après un mot de la demande.
    fn script(prompt: &str) -> &'static str {
        let last = prompt.rsplit("\n\n").next().unwrap_or("").to_lowercase();
        let has = |w: &str| last.contains(w);
        match () {
            _ if prompt.starts_with("[Capture") => "Je vois un bureau **bleu nuit** avec une fenêtre ouverte au milieu.",
            _ if prompt.starts_with("[Notes") => {
                "Ta première note a une faute, je te propose une correction.\n[[modif|1|Orthographe et titre plus clair|Idées de cadeaux|\
- Un livre pour **Sam**\\n- Des places de concert]]"
            }
            _ if has("rappel") => "C'est noté ✓\n[[rappel|2099-01-01T18:00|daily|Appeler Camille]]\n[[tache!|Préparer le dossier]]",
            _ if has("fichier") => "Je regarde dans tes fichiers.\n[[chercher|facture|pdf||]]",
            _ if has("notes") => "Je relis tes notes.\n[[revue|]]",
            _ if has("écran") => "Je regarde ton écran.\n[[ecran|]]",
            _ if has("mode") => "C'est parti.\n[[mode|Travail]]\n[[minuteur|25 min]]",
            _ if has("site") => "J'ouvre la page.\n[[site|https://example.com/]]\n[[note|Idée : un jardin sur le balcon]]",
            _ if has("long") => {
                "Voici un plan pour **organiser ta semaine** :\n\n1. Liste ce qui est *vraiment* important\n2. Bloque deux matinées sans réunion\n\
3. Garde le vendredi pour finir\n\n### À retenir\n- Une tâche à la fois\n- Des pauses courtes\n\n> Le mieux est l'ennemi du bien.\n\n\
```\nmatin  : travail de fond\naprès-midi : réunions\n```\nPlus de détails sur [example.com](https://example.com/). Tu peux aussi lancer `Minuteur`."
            }
            _ => "Bonjour ! Je peux t'aider à organiser ta journée, créer un rappel ou retrouver un fichier.",
        }
    }

    /// Envoie `text` par petits morceaux ; `wrap` met chacun au format du service.
    fn type_out(text: &str, stop: &Stop, on: &dyn Fn(Wire), wrap: impl Fn(&str) -> String) {
        let words: Vec<&str> = text.split_inclusive(' ').collect();
        for w in words.chunks(3) {
            if stop.asked() {
                return;
            }
            on(Wire::Lines(wrap(&w.concat())));
            std::thread::sleep(Duration::from_millis(45));
        }
    }

    /// Évènements de l'API de Claude pour une réflexion puis un texte.
    fn events(text: &str, stop: &Stop, on: &dyn Fn(Wire), wrap: impl Fn(Value) -> String) {
        let send = |v: Value| on(Wire::Lines(wrap(v)));
        let delta = |i: i32, v: Value| json!({"type": "content_block_delta", "index": i, "delta": v});
        send(json!({"type": "message_start", "message": {}}));
        send(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": "", "signature": "x"}}));
        type_out("L'utilisateur veut une réponse courte et utile. Je vérifie d'abord ce qui est prévu aujourd'hui.", stop, on, |t| {
            wrap(delta(0, json!({"type": "thinking_delta", "thinking": t})))
        });
        send(json!({"type": "content_block_stop", "index": 0}));
        send(json!({"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": ""}}));
        type_out(text, stop, on, |t| wrap(delta(1, json!({"type": "text_delta", "text": t}))));
        send(json!({"type": "content_block_stop", "index": 1}));
        send(json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}}));
    }

    pub fn claude(j: &ClaudeJob, stop: &Stop, on: &dyn Fn(Wire)) -> Wire {
        std::thread::sleep(Duration::from_millis(700));
        if j.prompt.contains("ERREUR") {
            on(Wire::Lines("{\"type\":\"result\",\"is_error\":true,\"result\":\"Not logged in · Please run /login\"}\n".into()));
            return Wire::Done { exit: 1, err: String::new() };
        }
        events(script(&j.prompt), stop, on, |ev| json!({"type": "stream_event", "event": ev}).to_string() + "\n");
        on(Wire::Lines(json!({"type": "result", "is_error": false, "result": "", "session_id": "essai"}).to_string() + "\n"));
        Wire::Done { exit: 0, err: String::new() }
    }

    pub fn http(a: &Ask, stop: &Stop, on: &dyn Fn(Wire)) -> Wire {
        std::thread::sleep(Duration::from_millis(500));
        let done = Wire::Done { exit: 0, err: String::new() };
        if a.method == "GET" {
            on(Wire::Lines(json!({"data": [{"id": "models/gemini-3.8-flash"}, {"id": "models/gemini-3.8-pro"}]}).to_string()));
            return done;
        }
        let text = "Bonjour ! Réponse d'essai, sans aucune requête envoyée sur internet.";
        if a.slot == keys::ANTHROPIC {
            events(text, stop, on, |ev| format!("data: {ev}\n\n"));
        } else {
            type_out(text, stop, on, |t| format!("data: {}\n\n", json!({"choices": [{"delta": {"content": t}}]})));
        }
        done
    }
}
