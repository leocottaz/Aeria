//! État de l'application : réglages, tâches, rappels, minuteur. Aucun dessin ici.
//! Les objets JSON sont gardés entiers : un champ que cette version ne connaît pas n'est jamais perdu.

use crate::clock::{end_of_day, now_ms, DAY_MS};
use crate::gfx::Color;
use crate::media::Source;
use crate::note;
use crate::store::Store;
use crate::sync::{self, Change, Ledger};
use std::cell::RefCell;
use serde_json::{json, Map, Value};

pub fn uid() -> String {
    use std::hash::{BuildHasher, Hasher};
    let r = std::hash::RandomState::new().build_hasher().finish();
    format!("{:x}{:06x}", now_ms(), r & 0xff_ffff)
}

pub fn list(v: Option<Value>) -> Vec<Map<String, Value>> {
    match v {
        Some(Value::Array(a)) => a.into_iter().filter_map(|x| if let Value::Object(m) = x { Some(m) } else { None }).collect(),
        _ => Vec::new(),
    }
}

/// Lectures courtes d'un enregistrement.
pub trait Rec {
    fn s(&self, k: &str) -> &str;
    fn i(&self, k: &str) -> i64;
    fn b(&self, k: &str) -> bool;
}
impl Rec for Map<String, Value> {
    fn s(&self, k: &str) -> &str {
        self.get(k).and_then(Value::as_str).unwrap_or("")
    }
    fn i(&self, k: &str) -> i64 {
        self.get(k).and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))).unwrap_or(0)
    }
    fn b(&self, k: &str) -> bool {
        self.get(k).and_then(Value::as_bool).unwrap_or(false)
    }
}

/// Sans casse, accents ni espaces en trop : pour comparer ce que dit l'utilisateur à ce qui est enregistré.
pub fn fold(s: &str) -> String {
    let plain = |c: char| match c {
        'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => 'a',
        'ç' => 'c',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'î' | 'ï' | 'í' | 'ì' => 'i',
        'ô' | 'ö' | 'ó' | 'ò' | 'õ' => 'o',
        'û' | 'ù' | 'ü' | 'ú' => 'u',
        'ÿ' | 'ý' => 'y',
        'ñ' => 'n',
        c => c,
    };
    // Un accent peut aussi suivre sa lettre (texte venu d'ailleurs).
    let s: String = s.to_lowercase().chars().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).map(plain).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Place du nom (déjà réduit par `fold`) égal à `text`, sinon du seul qui le contient ou qu'il contient.
pub fn near(text: &str, names: impl Iterator<Item = String>) -> Option<usize> {
    let q = fold(text);
    let names: Vec<String> = names.collect();
    if q.is_empty() {
        return None;
    }
    names.iter().position(|n| *n == q).or_else(|| {
        let mut like = (0..names.len()).filter(|&i| !names[i].is_empty() && (names[i].contains(&q) || q.contains(&names[i])));
        like.next().filter(|_| like.next().is_none())
    })
}

// ------------------------------------------------------------------ réglages

#[derive(Clone, PartialEq)]
pub struct Settings {
    /// nom de la couleur d'accent (`ACCENTS`)
    pub accent_name: &'static str,
    pub mode: i32,
    pub reveal_delay: i32,
    pub hide_delay: i32,
    pub fullscreen_reveal: bool,
    pub width: f32,
    pub panel_h: f32,
    pub flare: f32,
    pub dock_x: f32,
    pub dark: bool,
    pub accent: Color,
    pub accent2: Color,
    pub reduce: bool,
    pub sound: bool,
    pub timer_pill: bool,
    /// appli suivie par le lecteur
    pub music_source: Source,
    /// montrer le morceau à chaque changement
    pub music_reveal: bool,
    /// couleurs du dock tirées de la pochette
    pub music_tint: bool,
    /// colonne des paroles ouverte dans l'onglet Musique, et paroles dans le mini-dock
    pub lyrics_open: bool,
    pub mini_lyrics: bool,
    /// rappel ou minuteur sans réponse : l'alerte reste dans le mini-dock (sinon une cloche)
    pub alert_stay: bool,
    /// prévenir quand la batterie du téléphone est faible
    pub phone_low: bool,
    /// notifications et codes envoyés par le téléphone, qui choisit lesquels
    pub phone_notes: bool,
    pub phone_codes: bool,
    pub phone_notes_text: bool,
    /// notifications des autres applis, et leur contenu
    pub app_notifs: bool,
    pub app_notifs_text: bool,
    /// proposer une action pour ce qui vient d'être copié : en général, puis par genre
    pub clip_offer: bool,
    /// touche maintenue : dicter une consigne, écrite dans l'appli active
    pub voice_write: bool,
    /// touche à maintenir (`write::KEYS`)
    pub voice_write_key: &'static str,
    /// qui rédige : `groq` ou `claude` (Claude Code, Haiku)
    pub voice_write_by: &'static str,
    pub clip_date: bool,
    pub clip_link: bool,
    pub clip_text: bool,
    pub clip_phone: bool,
    pub clip_address: bool,
    pub clip_calc: bool,
    /// un ami qui toque s'affiche dans la pastille (sinon, seulement une trace dans la liste)
    pub friend_knock: bool,
    /// connexion de la conversation : « pro », « api », « free » ou « chatgpt »
    pub backend: &'static str,
    /// dernier choix dans la catégorie Claude : « pro » ou « api »
    pub claude_mode: &'static str,
    pub cc_model: &'static str,
    /// modèle de l'API, « auto » = selon la qualité
    pub model: String,
    pub effort: &'static str,
    pub free_service: &'static str,
    /// modèle gratuit, vide = automatique
    pub free_model: String,
    pub free_fallback: bool,
    pub web_search: bool,
    pub screen_access: bool,
    pub custom_instr: String,
    /// dire « Aeria » ouvre le dock
    pub voice_wake: bool,
    pub voice_model: &'static str,
    /// moteur de la voix : `whisper` (tout sur ce PC) ou `groq` (« Aeria » par Windows, la phrase par Groq ; Windows)
    pub voice_engine: &'static str,
    pub update_check: bool,
    /// proposer aussi les préversions (`vX.Y.Z-dev1`)
    pub update_dev: bool,
    pub update_skipped: String,
    /// répondre par Claude Code aux questions posées sur le téléphone
    pub phone_chat: bool,
    /// obéir au téléphone : verrouiller, démarrer ou arrêter un mode
    pub phone_orders: bool,
}

/// La valeur enregistrée si elle est connue, sinon la première.
fn pick(v: &str, all: &[&'static str]) -> &'static str {
    all.iter().find(|x| **x == v).unwrap_or(&all[0])
}

/// Couleurs d'accent : identifiant, teinte principale, seconde teinte.
pub const ACCENTS: [(&str, u32, u32); 6] = [
    ("violet", 0x8b7cff, 0x5ac8fa),
    ("bleu", 0x3d8bff, 0x46e0d3),
    ("rose", 0xff5fa8, 0xffa45c),
    ("vert", 0x2fcf8a, 0x9be15d),
    ("orange", 0xff8a3d, 0xffd166),
    ("graphite", 0x9aa3b5, 0xd6dbe6),
];

impl Settings {
    /// Le téléphone peut envoyer ses notifications ou ses codes à ce PC.
    pub fn phone_live(&self) -> bool {
        self.phone_notes || self.phone_codes
    }

    pub fn read(v: &Map<String, Value>) -> Settings {
        let num = |k: &str, d: f64, lo: f64, hi: f64| v.get(k).and_then(Value::as_f64).unwrap_or(d).clamp(lo, hi);
        let on = |k: &str, d: bool| v.get(k).and_then(Value::as_bool).unwrap_or(d);
        let (accent_name, a, b) = *ACCENTS.iter().find(|x| x.0 == v.s("accent")).unwrap_or(&ACCENTS[0]);
        Settings {
            accent_name,
            mode: num("mode", 0.0, 0.0, 1.0) as i32,
            reveal_delay: num("revealDelay", 550.0, 0.0, 5000.0) as i32,
            hide_delay: num("hideDelay", 700.0, 150.0, 10000.0) as i32,
            fullscreen_reveal: on("fullscreenReveal", false),
            width: num("width", 680.0, 480.0, 1200.0) as f32,
            panel_h: num("panelH", 540.0, 320.0, 900.0) as f32,
            flare: num("flare", 18.0, 0.0, 32.0) as f32,
            dock_x: num("dockX", 0.0, -4000.0, 4000.0) as f32,
            dark: v.s("theme") != "light",
            accent: Color::hex(a),
            accent2: Color::hex(b),
            reduce: on("reduceMotion", false),
            sound: on("sound", true),
            timer_pill: on("timerPill", false),
            music_source: Source::read(v.s("musicSource")),
            music_reveal: on("musicReveal", true),
            music_tint: on("musicTint", true),
            lyrics_open: on("lyricsOpen", true),
            mini_lyrics: on("miniLyrics", true),
            alert_stay: on("alertStay", true),
            phone_low: on("phoneLow", true),
            phone_notes: on("phoneNotes", true),
            phone_codes: on("phoneCodes", true),
            phone_notes_text: on("phoneNotesText", true),
            app_notifs: on("appNotifs", false),
            app_notifs_text: on("appNotifsText", true),
            clip_offer: crate::offer::ON && on("clipOffer", false),
            clip_date: on("clipDate", true),
            clip_link: on("clipLink", true),
            clip_text: on("clipText", true),
            clip_phone: on("clipPhone", true),
            clip_address: on("clipAddress", true),
            clip_calc: on("clipCalc", true),
            friend_knock: on("friendKnock", true),
            backend: pick(v.s("backend"), &["pro", "api", "free", "chatgpt"]),
            claude_mode: match v.s("backend") {
                b @ ("pro" | "api") => pick(b, &["pro", "api"]),
                _ => pick(v.s("claudeMode"), &["pro", "api"]),
            },
            cc_model: pick(v.s("ccModel"), &["default", "opus", "sonnet", "haiku"]),
            model: if v.s("model").is_empty() { "auto".into() } else { v.s("model").into() },
            effort: pick(v.s("effort"), &["low", "medium", "high"]),
            free_service: pick(v.s("freeService"), &["gemini", "groq"]),
            free_model: v.s("freeModel").into(),
            free_fallback: on("freeFallback", false),
            web_search: on("webSearch", true),
            screen_access: on("screenAccess", true),
            custom_instr: v.s("customInstr").into(),
            voice_wake: on("voiceWake", false),
            voice_write: on("voiceWrite", false),
            voice_write_key: pick(v.s("voiceWriteKey"), &crate::write::KEYS.map(|k| k.0)),
            voice_write_by: pick(v.s("voiceWriteBy"), &["groq", "claude"]),
            voice_model: pick(v.s("voiceModel"), &["small", "base", "medium"]),
            voice_engine: if cfg!(windows) { pick(v.s("voiceEngine"), &["whisper", "groq"]) } else { "whisper" },
            update_check: on("updateCheck", true),
            update_dev: on("updateDev", false),
            update_skipped: v.s("updateSkipped").into(),
            phone_chat: on("phoneChat", true),
            phone_orders: on("phoneOrders", true),
        }
    }
}

// ------------------------------------------------------------------ minuteur

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TimerState {
    Idle,
    Running,
    Paused,
    Ringing,
}

pub struct Timer {
    pub down: bool,
    pub duration: i64,
    started: Option<i64>,
    elapsed: i64,
    ringing: bool,
}

impl Timer {
    fn read(v: Option<Value>) -> Timer {
        let m = match v {
            Some(Value::Object(m)) => m,
            _ => Map::new(),
        };
        Timer {
            down: m.s("mode") != "up",
            duration: if m.i("duration") > 0 { m.i("duration") } else { 300_000 },
            started: m.get("startedAt").filter(|v| v.is_number()).map(|_| m.i("startedAt")),
            elapsed: m.i("elapsed"),
            ringing: m.b("ringing"),
        }
    }
    fn json(&self) -> Value {
        let mode = if self.down { "down" } else { "up" };
        json!({"mode": mode, "duration": self.duration, "startedAt": self.started, "elapsed": self.elapsed, "ringing": self.ringing})
    }
    pub fn elapsed(&self, now: i64) -> i64 {
        self.elapsed + self.started.map_or(0, |s| now - s)
    }
    pub fn remaining(&self, now: i64) -> i64 {
        (self.duration - self.elapsed(now)).max(0)
    }
    pub fn state(&self) -> TimerState {
        match (self.ringing, self.started, self.elapsed) {
            (true, ..) => TimerState::Ringing,
            (_, Some(_), _) => TimerState::Running,
            (_, None, 0) => TimerState::Idle,
            _ => TimerState::Paused,
        }
    }
    /// Texte affiché et part restante (0 à 1).
    pub fn card(&self, now: i64) -> (String, f32) {
        if self.ringing {
            return (fmt_clock(0, false), 0.0);
        }
        if self.down {
            let left = if self.state() == TimerState::Idle { self.duration } else { self.remaining(now) };
            (fmt_clock(left, false), left as f32 / self.duration.max(1) as f32)
        } else {
            let e = self.elapsed(now);
            (fmt_clock(e, true), (e % 60_000) as f32 / 60_000.0)
        }
    }
    fn start(&mut self, now: i64) {
        if self.down && self.remaining(now) <= 0 {
            self.elapsed = 0;
        }
        self.ringing = false;
        self.started = Some(now);
    }
    fn pause(&mut self, now: i64) {
        self.elapsed = self.elapsed(now);
        self.started = None;
    }
    fn reset(&mut self) {
        (self.started, self.elapsed, self.ringing) = (None, 0, false);
    }
    /// Vrai au moment où le compte à rebours se termine.
    fn check(&mut self, now: i64) -> bool {
        if !self.down || self.started.is_none() || self.remaining(now) > 0 {
            return false;
        }
        (self.elapsed, self.started, self.ringing) = (self.duration, None, true);
        true
    }
}

/// « 05:09 », « 1:05:09 ». Le compte à rebours arrondit au-dessus.
pub fn fmt_clock(ms: i64, up: bool) -> String {
    let s = if up { ms / 1000 } else { (ms + 999) / 1000 };
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") }
}

pub fn fmt_duration(ms: i64) -> String {
    let s = (ms + 500) / 1000;
    let parts: Vec<String> =
        [(s / 3600, "h"), (s / 60 % 60, "min"), (s % 60, "s")].iter().filter(|p| p.0 > 0).map(|p| format!("{} {}", p.0, p.1)).collect();
    if parts.is_empty() { "0 s".into() } else { parts.join(" ") }
}

// ------------------------------------------------------------------ notes

/// Notes enregistrées ; vrai si l'une d'elles était dans l'ancien format `{ text, color }`.
fn notes(v: Option<Value>) -> (Vec<Map<String, Value>>, bool) {
    let mut notes = list(v);
    let mut old = false;
    for n in notes.iter_mut().filter(|n| !n.get("html").is_some_and(Value::is_string)) {
        old = true;
        let theme = match n.s("color") {
            "violet" => "aurore",
            "cyan" => "ocean",
            c @ ("rose" | "ambre") => c,
            "vert" => "foret",
            _ => "verre",
        };
        let id = if n.s("id").is_empty() { uid() } else { n.s("id").into() };
        let updated = if n.i("updated") > 0 { n.i("updated") } else { now_ms() };
        let html = note::to_html(&note::from_text(n.s("text")));
        *n = list(Some(json!([{"id": id, "title": "", "html": html, "theme": theme, "updated": updated}]))).remove(0);
    }
    (notes, old)
}

// ------------------------------------------------------------------ modèle

/// Alerte affichée dans la barre à la place du champ « Demander ».
#[derive(Clone, PartialEq)]
pub struct Alert {
    /// id du rappel, ou "timer"
    pub id: String,
    pub text: String,
    pub until: i64,
}

pub struct Model {
    store: Store,
    raw_settings: Map<String, Value>,
    /// réglages en vigueur : ceux de l'utilisateur, sauf ce que le mode en cours impose
    pub settings: Settings,
    /// réglages de l'utilisateur, montrés par les pages de Réglages
    pub own: Settings,
    pub modes: Vec<Map<String, Value>>,
    /// mode en cours : id et heure de démarrage
    pub active: Option<(String, i64)>,
    pub todos: Vec<Map<String, Value>>,
    pub reminders: Vec<Map<String, Value>>,
    pub timer: Timer,
    pub alerts: Vec<Alert>,
    pub notes: Vec<Map<String, Value>>,
    /// dossiers de notes (un seul niveau) : id, nom, date de création
    pub folders: Vec<Map<String, Value>>,
    /// fichiers de l'étagère : id, chemin, dossier ou non, taille (propre à cet ordinateur)
    pub shelf: Vec<Map<String, Value>>,
    /// conversation du téléphone : questions et réponses (synchronisée)
    pub phone_chat: Vec<Map<String, Value>>,
    /// fichiers envoyés, que le téléphone n'a pas encore pris (synchronisée)
    pub phone_files: Vec<Map<String, Value>>,
    /// fichiers partagés sur le téléphone, à prendre (synchronisée)
    pub pc_files: Vec<Map<String, Value>>,
    /// liens envoyés, que le téléphone n'a pas encore montrés (synchronisée)
    pub phone_links: Vec<Map<String, Value>>,
    /// téléphones presque déchargés (synchronisée)
    pub phone_low: Vec<Map<String, Value>>,
    /// ordres du téléphone, à exécuter (synchronisée)
    pub pc_orders: Vec<Map<String, Value>>,
    /// les PC du compte et leur mode en cours (synchronisée)
    pub pcs: Vec<Map<String, Value>>,
    /// gros fichiers en route entre PC et téléphone (synchronisée)
    pub direct: Vec<Map<String, Value>>,
    /// photos de profil : `me` et les amis
    faces: Vec<Map<String, Value>>,
    /// change avec elles
    pub faces_rev: u64,
    /// change à chaque modification des notes ou des dossiers
    pub notes_rev: u64,
    /// registre de la synchro avec les autres appareils ; `None` tant qu'elle n'est pas activée
    ledger: RefCell<Option<Ledger>>,
    /// changements trouvés depuis le dernier passage du dock, à transmettre au fil d'envoi
    fresh: RefCell<Vec<Change>>,
}

impl Model {
    pub fn load(store: Store) -> Model {
        let raw = match store.load("settings") {
            Some(Value::Object(m)) => m,
            _ => Map::new(),
        };
        let (notes, old) = notes(store.load("notes"));
        let own = Settings::read(&raw);
        let modes = list(store.load("modes").or_else(|| store.load("routines")));
        let active = store.load("activeMode");
        let active = active.as_ref().and_then(Value::as_object).map(|a| (a.s("id").to_string(), a.i("since")));
        let mut m = Model {
            settings: own.clone(),
            own,
            modes,
            active,
            raw_settings: raw,
            todos: list(store.load("todos")),
            reminders: list(store.load("reminders")),
            timer: Timer::read(store.load("timer")),
            alerts: Vec::new(),
            notes,
            folders: list(store.load("noteFolders")),
            shelf: list(store.load("shelf")),
            phone_chat: list(store.load("phoneChat")),
            phone_files: list(store.load("phoneFiles")),
            pc_files: list(store.load("pcFiles")),
            phone_links: list(store.load("phoneLinks")),
            phone_low: list(store.load("phoneLow")),
            pc_orders: list(store.load("pcOrders")),
            pcs: list(store.load("pcs")),
            direct: list(store.load("direct")),
            faces: list(store.load("faces")),
            faces_rev: 0,
            notes_rev: 0,
            ledger: RefCell::new(match store.load("sync") {
                v @ Some(Value::Object(_)) => Some(Ledger::read(v)),
                _ => None,
            }),
            fresh: RefCell::default(),
            store,
        };
        if old {
            m.save("notes");
        }
        m.apply_mode();
        // Ce qui a changé pendant que le dock était fermé (ou par une autre version) part aussi.
        m.track_all();
        m
    }

    /// Autres données gardées d'une fois sur l'autre (conversation, recherches…).
    pub fn load_key(&self, key: &str) -> Option<Value> {
        self.store.load(key)
    }
    pub fn save_key(&self, key: &str, v: &Value) {
        if let Err(e) = self.store.save(key, v) {
            eprintln!("Enregistrement de {key} impossible : {e}");
        }
    }
    /// Dossier des clés API.
    pub fn keys_dir(&self) -> &std::path::Path {
        self.store.keys_dir()
    }

    /// Contenu enregistré d'une clé du modèle.
    fn value(&self, key: &str) -> Value {
        let objects = |l: &[Map<String, Value>]| Value::Array(l.iter().cloned().map(Value::Object).collect());
        match key {
            "todos" => objects(&self.todos),
            "reminders" => objects(&self.reminders),
            "notes" => objects(&self.notes),
            "noteFolders" => objects(&self.folders),
            "timer" => self.timer.json(),
            "modes" => objects(&self.modes),
            "phoneChat" => objects(&self.phone_chat),
            "phoneFiles" => objects(&self.phone_files),
            "pcFiles" => objects(&self.pc_files),
            "phoneLinks" => objects(&self.phone_links),
            "phoneLow" => objects(&self.phone_low),
            "pcOrders" => objects(&self.pc_orders),
            "pcs" => objects(&self.pcs),
            "direct" => objects(&self.direct),
            "faces" => objects(&self.faces),
            "activeMode" => self.active.as_ref().map_or(Value::Null, |(id, t)| json!({"id": id, "since": t})),
            _ => Value::Object(self.raw_settings.clone()),
        }
    }
    fn save(&self, key: &str) {
        let v = self.value(key);
        self.save_key(key, &v);
        self.track(key, &v);
    }
    /// Comme `save`, pour un changement automatique (rappel qui sonne) : voir `Ledger::diff_auto`.
    fn save_auto(&self, key: &str) {
        let v = self.value(key);
        self.save_key(key, &v);
        let mut l = self.ledger.borrow_mut();
        let Some(l) = l.as_mut() else { return };
        let new = l.diff_auto(key, &v, now_ms());
        if !new.is_empty() {
            self.fresh.borrow_mut().extend(new);
            self.save_key("sync", &l.json());
        }
    }

    // ---------------------------------------------------------- synchro

    /// Relève les changements d'une clé pour la synchro.
    fn track(&self, key: &str, v: &Value) {
        self.track_at(key, v, now_ms());
    }
    fn track_at(&self, key: &str, v: &Value, now: i64) {
        let mut l = self.ledger.borrow_mut();
        let Some(l) = l.as_mut() else { return };
        let new = l.diff(key, v, now);
        if !new.is_empty() {
            self.fresh.borrow_mut().extend(new);
            self.save_key("sync", &l.json());
        }
    }
    fn track_all(&self) {
        self.track_all_at(now_ms());
    }
    fn track_all_at(&self, now: i64) {
        for k in sync::LISTS.into_iter().chain(["settings"]) {
            self.track_at(k, &self.value(k), now);
        }
    }
    pub fn sync_on(&self) -> bool {
        self.ledger.borrow().is_some()
    }
    /// Active la synchro : tout ce qui est ici partira au premier envoi. En rejoignant un compte qui a déjà des
    /// données (`join`), ce qui est ici est daté du tout début : la version du compte l'emporte (thème, accent…),
    /// et seuls les éléments qu'il n'a pas s'y ajoutent.
    pub fn sync_start(&mut self, join: bool) {
        *self.ledger.borrow_mut() = Some(Ledger::default());
        self.fresh.borrow_mut().clear();
        // Restes d'un ancien compte : ils ne concernent pas celui-ci.
        self.pc_orders.clear();
        self.pcs.clear();
        self.direct.clear();
        self.track_all_at(if join { 1 } else { now_ms() });
        // Rien à envoyer (dock tout neuf) : la synchro doit quand même se retrouver au prochain lancement.
        let l = self.ledger.borrow().as_ref().map(Ledger::json);
        self.save_key("sync", &l.unwrap_or(Value::Null));
    }
    pub fn sync_stop(&mut self) {
        *self.ledger.borrow_mut() = None;
        self.fresh.borrow_mut().clear();
        self.save_key("sync", &Value::Null);
    }
    /// Changements en attente d'envoi (au démarrage du fil d'envoi).
    pub fn sync_outbox(&self) -> Vec<Change> {
        self.fresh.borrow_mut().clear();
        self.ledger.borrow().as_ref().map_or(Vec::new(), |l| l.outbox.clone())
    }
    /// Changements trouvés depuis le dernier appel.
    pub fn sync_fresh(&self) -> Vec<Change> {
        std::mem::take(&mut *self.fresh.borrow_mut())
    }
    /// Nombre de changements pas encore reçus par le serveur.
    pub fn sync_pending(&self) -> usize {
        self.ledger.borrow().as_ref().map_or(0, |l| l.outbox.len())
    }
    pub fn sync_seen(&self) -> u64 {
        self.ledger.borrow().as_ref().map_or(0, |l| l.seen)
    }
    /// Le serveur a reçu ces changements.
    pub fn sync_sent(&mut self, done: &[Change]) {
        let mut l = self.ledger.borrow_mut();
        let Some(l) = l.as_mut() else { return };
        l.sent(done);
        self.save_key("sync", &l.json());
    }
    /// Applique les changements des autres appareils ; vrai si quelque chose a changé ici.
    pub fn absorb(&mut self, changes: &[Change], seen: u64) -> bool {
        let mut touched: Vec<&str> = Vec::new();
        {
            let mut l = self.ledger.borrow_mut();
            let Some(l) = l.as_mut() else { return false };
            l.seen = seen;
            for c in changes {
                if !l.accept(c) {
                    continue;
                }
                match c.kind.as_str() {
                    "todos" => sync::apply_list(&mut self.todos, c),
                    "reminders" => sync::apply_list(&mut self.reminders, c),
                    "notes" => sync::apply_list(&mut self.notes, c),
                    "noteFolders" => sync::apply_list(&mut self.folders, c),
                    "modes" => sync::apply_list(&mut self.modes, c),
                    "phoneChat" => sync::apply_list(&mut self.phone_chat, c),
                    "phoneFiles" => sync::apply_list(&mut self.phone_files, c),
                    "pcFiles" => sync::apply_list(&mut self.pc_files, c),
                    "phoneLinks" => sync::apply_list(&mut self.phone_links, c),
                    "phoneLow" => sync::apply_list(&mut self.phone_low, c),
                    "pcOrders" => sync::apply_list(&mut self.pc_orders, c),
                    "pcs" => sync::apply_list(&mut self.pcs, c),
                    "direct" => sync::apply_list(&mut self.direct, c),
                    "faces" => sync::apply_list(&mut self.faces, c),
                    "settings" => sync::apply_setting(&mut self.raw_settings, c),
                    _ => continue,
                }
                let k = sync::LISTS.into_iter().chain(["settings"]).find(|k| *k == c.kind).unwrap_or("settings");
                if !touched.contains(&k) {
                    touched.push(k);
                }
            }
            self.save_key("sync", &l.json());
        }
        if touched.contains(&"settings") {
            self.own = Settings::read(&self.raw_settings);
            self.apply_mode();
        }
        if touched.iter().any(|k| *k == "notes" || *k == "noteFolders") {
            self.notes_rev += 1;
        }
        self.faces_rev += touched.contains(&"faces") as u64;
        if touched.contains(&"reminders") {
            // Un rappel arrêté ou supprimé ailleurs ne sonne plus ici.
            let (r, gone) = (&self.reminders, |id: &str| changes.iter().any(|c| c.kind == "reminders" && c.id == id));
            self.alerts.retain(|a| !gone(&a.id) || r.iter().any(|x| x.s("id") == a.id && !x.b("done")));
        }
        for k in &touched {
            // Le registre connaît déjà ces versions : rien ne repart.
            self.save(k);
        }
        !touched.is_empty()
    }

    pub fn save_phone_chat(&self) {
        self.save("phoneChat");
    }

    /// Annonce au téléphone un fichier déposé sur le relais ; oublie ceux que le relais n'a plus.
    pub fn phone_file_add(&mut self, f: Map<String, Value>) {
        let old = now_ms() - crate::relay::KEEP_FILES;
        self.phone_files.retain(|f| f.i("created") > old);
        self.phone_files.push(f);
        self.save("phoneFiles");
    }

    /// Lien, numéro (`tel:`, `smsto:`) ou adresse (`geo:`) à montrer sur le téléphone ; ceux qu'il n'a pas pris en une semaine sont oubliés.
    pub fn phone_link_add(&mut self, url: &str) {
        let old = now_ms() - crate::relay::KEEP_FILES;
        self.phone_links.retain(|l| l.i("created") > old);
        let v = json!({"id": uid(), "url": url, "created": now_ms()});
        self.phone_links.extend(list(Some(Value::Array(vec![v]))));
        self.save("phoneLinks");
    }

    /// Photo de profil (JPEG en base64) : `me`, ou l'`uid` d'un ami.
    pub fn face(&self, id: &str) -> Option<&str> {
        self.faces.iter().find(|f| f.s("id") == id).and_then(|f| f.get("d")?.as_str())
    }
    /// Range une photo dans le compte, ou l'enlève.
    pub fn set_face(&mut self, id: &str, photo: Option<&str>) {
        if self.face(id) == photo {
            return;
        }
        self.faces.retain(|f| f.s("id") != id);
        self.faces.extend(photo.map(|d| list(Some(json!([{"id": id, "d": d}]))).remove(0)));
        self.faces_rev += 1;
        self.save("faces");
    }
    /// Compte quitté sur ce PC : ses photos n'ont plus rien à y faire.
    pub fn drop_faces(&mut self) {
        self.faces.clear();
        self.faces_rev += 1;
        self.save("faces");
    }

    /// Fichier du téléphone rangé ici (ou perdu) : plus aucun appareil n'a à le prendre.
    pub fn pc_file_done(&mut self, id: &str) {
        self.pc_files.retain(|f| f.s("id") != id);
        self.save("pcFiles");
    }

    /// Ordres du téléphone exécutés : retirés partout, ce qui lui sert de réponse.
    pub fn pc_orders_done(&mut self, done: impl Fn(&Map<String, Value>) -> bool) {
        self.pc_orders.retain(|o| !done(o));
        self.save("pcOrders");
    }
    pub fn save_direct(&self) {
        self.save("direct");
    }
    pub fn save_pcs(&self) {
        self.save("pcs");
    }

    pub fn save_modes(&self) {
        self.save("modes");
        self.save("activeMode");
    }

    /// Change un réglage ; les valeurs hors bornes sont ramenées par `Settings::read`.
    pub fn set(&mut self, key: &str, v: impl Into<Value>) {
        self.raw_settings.insert(key.into(), v.into());
        self.own = Settings::read(&self.raw_settings);
        self.apply_mode();
        self.save("settings");
    }
    pub fn setting(&self, key: &str) -> &str {
        self.raw_settings.s(key)
    }
    pub fn set_dock_x(&mut self, x: f32) {
        self.set("dockX", x.round() as i64);
    }

    // ---------------------------------------------------------- notes

    fn notes_changed(&mut self) {
        self.notes_rev += 1;
        self.save("notes");
    }
    /// Indices dans `notes`, la plus récente d'abord.
    pub fn notes_by_recent(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.notes.len()).collect();
        v.sort_by_key(|&i| -self.notes[i].i("updated"));
        v
    }
    pub fn note(&self, id: &str) -> Option<&Map<String, Value>> {
        self.notes.iter().find(|n| n.s("id") == id)
    }
    /// Dossier d'une note, s'il existe encore ; `None` = à la racine du carnet.
    pub fn note_folder<'a>(&self, n: &'a Map<String, Value>) -> Option<&'a str> {
        Some(n.s("folder")).filter(|f| !f.is_empty() && self.folder(f).is_some())
    }
    /// Notes d'un dossier (`None` = racine), la plus récente d'abord.
    pub fn notes_in(&self, folder: Option<&str>) -> Vec<usize> {
        let mut v = self.notes_by_recent();
        v.retain(|&i| self.note_folder(&self.notes[i]) == folder);
        v
    }
    pub fn add_note(&mut self, folder: Option<&str>) -> String {
        let id = uid();
        let folder = folder.filter(|f| self.folder(f).is_some()).unwrap_or("");
        let n = json!({"id": id, "title": "", "html": "", "theme": "verre", "folder": folder, "updated": now_ms()});
        self.notes.splice(0..0, list(Some(json!([n]))));
        self.notes_changed();
        id
    }
    /// Note ajoutée par Aeria : texte brut, thèmes pris à tour de rôle.
    pub fn add_note_text(&mut self, text: &str) {
        const THEMES: [&str; 7] = ["aurore", "ocean", "crepuscule", "rose", "ambre", "foret", "nuit"];
        let html = note::to_html(&note::from_text(text));
        let theme = THEMES[self.notes.len() % THEMES.len()];
        let n = json!({"id": uid(), "title": "", "html": html, "theme": theme, "updated": now_ms()});
        self.notes.splice(0..0, list(Some(json!([n]))));
        self.notes_changed();
    }
    pub fn edit_note(&mut self, id: &str, title: &str, html: &str) {
        let Some(n) = self.notes.iter_mut().find(|n| n.s("id") == id) else { return };
        n.insert("title".into(), json!(title));
        n.insert("html".into(), json!(html));
        n.insert("updated".into(), json!(now_ms()));
        self.notes_changed();
    }
    pub fn theme_note(&mut self, id: &str, theme: &str) {
        let Some(n) = self.notes.iter_mut().find(|n| n.s("id") == id) else { return };
        n.insert("theme".into(), json!(theme));
        self.notes_changed();
    }
    pub fn delete_note(&mut self, id: &str) {
        self.notes.retain(|n| n.s("id") != id);
        self.notes_changed();
    }
    /// Range une note dans un dossier (`""` = racine). Sa date de modification ne change pas.
    pub fn move_note(&mut self, id: &str, folder: &str) {
        let folder = if self.folder(folder).is_some() { folder } else { "" };
        let Some(n) = self.notes.iter_mut().find(|n| n.s("id") == id) else { return };
        n.insert("folder".into(), json!(folder));
        self.notes_changed();
    }

    // ---------------------------------------------------------- dossiers de notes

    fn folders_changed(&mut self) {
        self.notes_rev += 1;
        self.save("noteFolders");
    }
    /// Dossiers dans l'ordre alphabétique (sans tenir compte de la casse), les sans-nom à la fin.
    pub fn folders_sorted(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.folders.len()).collect();
        v.sort_by_cached_key(|&i| {
            let name = self.folders[i].s("name").to_lowercase();
            (name.is_empty(), name, self.folders[i].i("created"))
        });
        v
    }
    pub fn folder(&self, id: &str) -> Option<&Map<String, Value>> {
        self.folders.iter().find(|f| f.s("id") == id)
    }
    pub fn add_folder(&mut self, name: &str) -> String {
        let id = uid();
        let f = json!({"id": id, "name": name.trim(), "created": now_ms()});
        self.folders.extend(list(Some(json!([f]))));
        self.folders_changed();
        id
    }
    pub fn rename_folder(&mut self, id: &str, name: &str) {
        let Some(f) = self.folders.iter_mut().find(|f| f.s("id") == id) else { return };
        if f.s("name") == name.trim() {
            return;
        }
        f.insert("name".into(), json!(name.trim()));
        self.folders_changed();
    }
    /// Supprime un dossier : ses notes reviennent à la racine, aucune n'est effacée.
    pub fn delete_folder(&mut self, id: &str) {
        self.folders.retain(|f| f.s("id") != id);
        let mut moved = false;
        for n in self.notes.iter_mut().filter(|n| n.s("folder") == id) {
            n.insert("folder".into(), json!(""));
            moved = true;
        }
        if moved {
            self.notes_changed();
        }
        self.folders_changed();
    }

    // ---------------------------------------------------------- tâches

    /// À faire : importantes d'abord, puis les plus récentes. Indices dans `todos`.
    pub fn open_todos(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.todos.len()).filter(|&i| !self.todos[i].b("done")).collect();
        v.sort_by_key(|&i| (!self.todos[i].b("star"), -self.todos[i].i("created")));
        v
    }
    pub fn done_todos(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.todos.len()).filter(|&i| self.todos[i].b("done")).collect();
        v.sort_by_key(|&i| -self.todos[i].i("doneAt"));
        v
    }
    /// Ajoute une tâche et renvoie son id ; `None` si le texte est vide.
    /// Pose des fichiers sur l'étagère ; renvoie les nouveaux (ni déjà là, ni au-delà de la limite).
    pub fn shelf_add(&mut self, items: Vec<Map<String, Value>>) -> Vec<String> {
        let mut new = Vec::new();
        for f in items {
            if self.shelf.len() < crate::shelf::MAX && !self.shelf.iter().any(|o| o.s("path") == f.s("path")) {
                new.push(f.s("id").to_string());
                self.shelf.push(f);
            }
        }
        self.save_shelf();
        new
    }
    pub fn shelf_remove(&mut self, ids: &[String]) {
        self.shelf.retain(|f| !ids.iter().any(|i| i == f.s("id")));
        self.save_shelf();
    }
    fn save_shelf(&self) {
        self.save_key("shelf", &Value::Array(self.shelf.iter().cloned().map(Value::Object).collect()));
    }

    pub fn add_todo(&mut self, text: &str) -> Option<String> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return None;
        }
        let id = uid();
        let v = json!({"id": id, "text": text, "done": false, "star": false, "created": now_ms(), "doneAt": 0});
        self.todos.extend(list(Some(Value::Array(vec![v]))));
        self.save("todos");
        Some(id)
    }
    /// Coche la tâche à faire de ce texte (sans casse ni accents), sinon la seule qui lui ressemble.
    pub fn complete_todo_text(&mut self, text: &str) -> Option<String> {
        let open = self.open_todos();
        let i = open[near(text, open.iter().map(|&i| fold(self.todos[i].s("text"))))?];
        let (id, text) = (self.todos[i].s("id").to_string(), self.todos[i].s("text").to_string());
        self.set_done(&id, true);
        Some(text)
    }
    fn todo(&mut self, id: &str) -> Option<&mut Map<String, Value>> {
        self.todos.iter_mut().find(|t| t.s("id") == id)
    }
    pub fn set_done(&mut self, id: &str, done: bool) {
        if let Some(t) = self.todo(id) {
            t.insert("done".into(), json!(done));
            t.insert("doneAt".into(), json!(if done { now_ms() } else { 0 }));
            self.save("todos");
        }
    }
    pub fn set_todo_text(&mut self, id: &str, text: &str) {
        if let Some(t) = self.todo(id) {
            t.insert("text".into(), json!(text.split_whitespace().collect::<Vec<_>>().join(" ")));
            self.save("todos");
        }
    }
    pub fn toggle_star(&mut self, id: &str) {
        if let Some(t) = self.todo(id) {
            let on = !t.b("star");
            t.insert("star".into(), json!(on));
            self.save("todos");
        }
    }
    pub fn delete_todo(&mut self, id: &str) {
        self.todos.retain(|t| t.s("id") != id);
        self.save("todos");
    }
    pub fn clear_done(&mut self) {
        self.todos.retain(|t| !t.b("done"));
        self.save("todos");
    }

    // ---------------------------------------------------------- rappels

    /// Rappels qui ont sonné, les plus récents d'abord.
    pub fn pending(&self) -> Vec<usize> {
        let r = &self.reminders;
        let mut v: Vec<usize> = (0..r.len()).filter(|&i| !r[i].b("done") && r[i].i("firedAt") > 0).collect();
        v.sort_by_key(|&i| -r[i].i("firedAt"));
        v
    }
    pub fn upcoming(&self) -> Vec<usize> {
        let r = &self.reminders;
        let mut v: Vec<usize> = (0..r.len()).filter(|&i| !r[i].b("done") && r[i].i("firedAt") == 0).collect();
        v.sort_by_key(|&i| r[i].i("due"));
        v
    }
    /// Les quinze derniers rappels faits.
    pub fn finished(&self) -> Vec<usize> {
        let r = &self.reminders;
        let mut v: Vec<usize> = (0..r.len()).filter(|&i| r[i].b("done")).collect();
        v.sort_by_key(|&i| -r[i].i("doneAt"));
        v.truncate(15);
        v
    }
    /// Ajoute un rappel et renvoie son id.
    pub fn add_reminder(&mut self, text: &str, due: i64, repeat: &str) -> String {
        let id = uid();
        let v = json!({"id": id, "text": text, "due": due, "repeat": repeat, "created": now_ms(), "firedAt": null, "done": false});
        self.reminders.extend(list(Some(Value::Array(vec![v]))));
        self.save("reminders");
        id
    }
    /// Modifie un rappel : texte, échéance, répétition. Il repart de zéro (ne sonne plus, anneau plein).
    /// Faux s'il n'existe plus (supprimé entre-temps, par exemple sur un autre appareil).
    pub fn update_reminder(&mut self, id: &str, text: &str, due: i64, repeat: &str) -> bool {
        let Some(r) = self.reminders.iter_mut().find(|r| r.s("id") == id) else { return false };
        r.insert("text".into(), json!(text));
        r.insert("due".into(), json!(due));
        r.insert("repeat".into(), json!(repeat));
        r.insert("created".into(), json!(now_ms()));
        r.insert("firedAt".into(), Value::Null);
        r.insert("done".into(), json!(false));
        r.remove("doneAt");
        self.alerts.retain(|a| a.id != id);
        self.save("reminders");
        true
    }
    pub fn delete_reminder(&mut self, id: &str) {
        self.reminders.retain(|r| r.s("id") != id);
        self.alerts.retain(|a| a.id != id);
        self.save("reminders");
    }
    pub fn clear_finished(&mut self) {
        self.reminders.retain(|r| !r.b("done"));
        self.save("reminders");
    }
    /// Rappels de la carte d'accueil (ceux du jour, sinon le prochain) et nombre du jour.
    pub fn today(&self, now: i64) -> (Vec<usize>, usize) {
        let up = self.upcoming();
        let end = end_of_day(now);
        let today: Vec<usize> = up.iter().copied().filter(|&i| self.reminders[i].i("due") < end).collect();
        let n = today.len();
        (if n > 0 { today } else { up.into_iter().take(1).collect() }, n)
    }
    pub fn complete(&mut self, id: &str) {
        if let Some(r) = self.reminders.iter_mut().find(|r| r.s("id") == id) {
            r.insert("done".into(), json!(true));
            r.insert("doneAt".into(), json!(now_ms()));
            self.save("reminders");
        }
        self.alerts.retain(|a| a.id != id);
    }
    pub fn snooze(&mut self, id: &str, minutes: i64) {
        let due = now_ms() + minutes * 60_000;
        self.alerts.retain(|a| a.id != id);
        let Some(i) = self.reminders.iter().position(|r| r.s("id") == id) else { return };
        if !matches!(self.reminders[i].s("repeat"), "" | "none") {
            // Un rappel répété garde sa prochaine échéance : on en crée un ponctuel.
            let text = self.reminders[i].s("text").to_string();
            self.add_reminder(&text, due, "none");
            return;
        } else {
            let r = &mut self.reminders[i];
            r.insert("firedAt".into(), Value::Null);
            r.insert("created".into(), json!(now_ms()));
            r.insert("due".into(), json!(due));
        }
        self.save("reminders");
    }

    // ---------------------------------------------------------- minuteur

    pub fn timer_toggle(&mut self) {
        let now = now_ms();
        if self.timer.state() == TimerState::Running { self.timer.pause(now) } else { self.timer.start(now) }
        self.alerts.retain(|a| a.id != "timer");
        self.save("timer");
    }
    pub fn timer_reset(&mut self) {
        self.timer.reset();
        self.alerts.retain(|a| a.id != "timer");
        self.save("timer");
    }
    /// +1 min : pendant la course on prolonge ; une fois fini, on relance pour une minute.
    pub fn timer_minute(&mut self) {
        if self.timer.state() == TimerState::Ringing || self.timer.remaining(now_ms()) == 0 {
            self.timer_countdown(60_000);
        } else {
            self.timer.duration = (self.timer.duration + 60_000).min(DAY_MS);
            self.save("timer");
        }
    }
    /// Lance un compte à rebours de `ms`.
    pub fn timer_countdown(&mut self, ms: i64) {
        (self.timer.down, self.timer.duration) = (true, ms.clamp(1000, DAY_MS));
        self.timer.reset();
        self.timer_toggle();
    }
    pub fn timer_stopwatch(&mut self) {
        self.timer.reset();
        self.timer.down = false;
        self.timer_toggle();
    }
    /// État dit à Aeria ; rien si le minuteur ne sert pas.
    pub fn timer_status(&self) -> Option<String> {
        let (t, now) = (&self.timer, now_ms());
        let state = match t.state() {
            TimerState::Idle => return None,
            TimerState::Ringing => {
                return Some(format!("compte à rebours de {} terminé, la sonnerie attend l'utilisateur", fmt_duration(t.duration)));
            }
            TimerState::Running => "en cours",
            TimerState::Paused => "en pause",
        };
        Some(if t.down {
            let left = (t.remaining(now) + 999) / 1000 * 1000;
            format!("compte à rebours de {} {state}, reste {}", fmt_duration(t.duration), fmt_duration(left))
        } else {
            format!("chronomètre {state}, {} au compteur", fmt_duration(t.elapsed(now) / 1000 * 1000))
        })
    }
    /// Temps limité ou illimité ; refusé si le minuteur est en route.
    pub fn timer_mode(&mut self, down: bool) -> bool {
        if self.timer.state() != TimerState::Idle {
            return self.timer.down == down;
        }
        self.timer.down = down;
        self.save("timer");
        true
    }
    /// Une fois par seconde : échéances des rappels et du minuteur. Renvoie vrai si quelque chose a sonné.
    pub fn check(&mut self, now: i64) -> bool {
        self.alerts.retain(|a| a.until > now);
        let mut rang = false;
        let mut texts = Vec::new();
        for r in self.reminders.iter_mut() {
            if r.b("done") || r.i("firedAt") > 0 || r.i("due") > now || r.i("due") == 0 {
                continue;
            }
            match r.s("repeat") {
                "" | "none" => {
                    r.insert("firedAt".into(), json!(now));
                }
                repeat => {
                    let due = next_occurrence(r.i("due"), repeat, now);
                    r.insert("created".into(), json!(now));
                    r.insert("due".into(), json!(due));
                }
            }
            texts.push((r.s("id").to_string(), r.s("text").to_string()));
        }
        if !texts.is_empty() {
            self.save_auto("reminders");
            rang = true;
        }
        if self.timer.check(now) {
            self.save("timer");
            texts.push(("timer".into(), format!("Minuteur terminé · {}", fmt_duration(self.timer.duration))));
            rang = true;
        }
        for (id, text) in texts {
            self.alerts.retain(|a| a.id != id);
            self.alerts.push(Alert { id, text, until: now + 9000 });
        }
        rang
    }

    /// Nombre affiché par la cloche : rappels en attente et minuteur terminé.
    pub fn alert_count(&self) -> usize {
        self.pending().len() + (self.timer.state() == TimerState::Ringing) as usize
    }
}

fn next_occurrence(due: i64, repeat: &str, now: i64) -> i64 {
    aeria_core::reminder::next(due, repeat, now, |t| {
        let l = crate::clock::local(t);
        ((l.hour * 60 + l.min) as i64, l.weekday)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(name: &str) -> Model {
        let dir = std::env::temp_dir().join(format!("aeria-model-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Model::load(Store::at(dir))
    }

    #[test]
    fn synchro_gardee_sans_rien_a_envoyer() {
        let mut m = model("sync-vide");
        m.sync_start(false);
        assert!(matches!(m.store.load("sync"), Some(Value::Object(_))));
        m.sync_stop();
        assert!(!matches!(m.store.load("sync"), Some(Value::Object(_))));
    }

    #[test]
    fn dossiers_de_notes() {
        let mut m = model("folders");
        let cours = m.add_folder("  Cours ");
        let a = m.add_note(Some(&cours));
        let b = m.add_note(None);
        let c = m.add_note(Some("inconnu")); // dossier absent : la note va à la racine
        let id = |m: &Model, v: Vec<usize>| v.into_iter().map(|i| m.notes[i].s("id").to_string()).collect::<Vec<_>>();
        assert_eq!(m.folder(&cours).unwrap().s("name"), "Cours");
        assert_eq!(id(&m, m.notes_in(Some(&cours))), vec![a.clone()]);
        assert_eq!(id(&m, m.notes_in(None)).len(), 2);
        m.move_note(&b, &cours);
        m.move_note(&c, "nulle-part");
        assert_eq!(m.notes_in(Some(&cours)).len(), 2);
        assert_eq!(m.note(&c).unwrap().s("folder"), "");
        let z = m.add_folder("");
        m.add_folder("archives");
        assert_eq!(m.folders[m.folders_sorted()[0]].s("name"), "archives");
        assert_eq!(m.folders[*m.folders_sorted().last().unwrap()].s("id"), z, "sans nom à la fin");
        m.rename_folder(&cours, "Fac");
        assert_eq!(list(m.store.load("noteFolders")).iter().find(|f| f.s("id") == cours).unwrap().s("name"), "Fac");
        m.delete_folder(&cours);
        assert_eq!((m.notes.len(), m.notes_in(None).len(), m.folders.len()), (3, 3, 2), "aucune note perdue");
        assert!(list(m.store.load("notes")).iter().all(|n| n.s("folder").is_empty()));
    }

    #[test]
    fn taches_triees_et_enregistrees() {
        let mut m = model("todos");
        assert!(m.add_todo("   ").is_none());
        let a = m.add_todo("  lire   le rapport ").unwrap();
        let b = m.add_todo("arroser").unwrap();
        assert_eq!(m.todos[0].s("text"), "lire le rapport");
        m.toggle_star(&a);
        assert_eq!(m.todos[m.open_todos()[0]].s("id"), a);
        m.set_done(&b, true);
        assert_eq!((m.open_todos().len(), m.done_todos().len()), (1, 1));
        assert_eq!(list(m.store.load("todos")).len(), 2);
        m.clear_done();
        assert_eq!(m.todos.len(), 1);
    }

    #[test]
    fn rappel_sonne_puis_reporte() {
        let mut m = model("rem");
        let now = now_ms();
        m.reminders = list(Some(json!([{"id": "x", "text": "Appeler", "due": now - 5, "repeat": "none", "firedAt": null, "done": false, "extra": 1}])));
        assert!(m.check(now));
        assert!(!m.check(now), "ne sonne qu'une fois");
        assert_eq!((m.pending().len(), m.alerts.len()), (1, 1));
        m.snooze("x", 10);
        assert!(m.pending().is_empty() && m.alerts.is_empty());
        assert_eq!(m.upcoming().len(), 1);
        assert_eq!(m.reminders[0].i("extra"), 1, "champ inconnu conservé");
    }

    #[test]
    fn rappel_modifie() {
        let mut m = model("rem3");
        let now = now_ms();
        m.reminders = list(Some(json!([{"id": "x", "text": "Appeler", "due": now - 5, "repeat": "none", "firedAt": null, "done": false, "extra": 1}])));
        assert!(m.check(now));
        let later = now + 3_600_000;
        assert!(m.update_reminder("x", "Appeler Paul", later, "daily"));
        assert!(m.pending().is_empty() && m.alerts.is_empty(), "ne sonne plus");
        let r = &m.reminders[0];
        assert_eq!((r.s("text"), r.i("due"), r.s("repeat"), r.i("extra")), ("Appeler Paul", later, "daily", 1));
        assert_eq!(list(m.store.load("reminders"))[0].i("due"), later, "enregistré");
        assert!(!m.update_reminder("absent", "a", later, "none"));
    }

    #[test]
    fn repetition_jours_ouvres() {
        let now = now_ms();
        for d in 0..7 {
            let n = next_occurrence(now - d * DAY_MS, "weekdays", now);
            assert!(n > now && !matches!(crate::clock::local(n).weekday, 0 | 6));
        }
    }

    #[test]
    fn rappel_ajoute_fait_puis_efface() {
        let mut m = model("rem2");
        let due = now_ms() + 60_000;
        let a = m.add_reminder("Arroser", due, "weekly");
        let b = m.add_reminder("Appeler", due + 1, "none");
        assert_eq!(m.upcoming().len(), 2);
        m.snooze(&a, 10); // un rappel répété garde son échéance et en crée un ponctuel
        assert_eq!((m.upcoming().len(), m.reminders[0].i("due")), (3, due));
        m.complete(&b);
        assert_eq!((m.finished().len(), m.upcoming().len()), (1, 2));
        m.clear_finished();
        m.delete_reminder(&a);
        assert_eq!(list(m.store.load("reminders")).len(), 1);
    }

    #[test]
    fn minuteur_prolonge_ou_relance() {
        let mut m = model("timer");
        assert!(m.timer_mode(false) && m.timer_mode(true));
        m.timer_countdown(120_000);
        m.timer_minute();
        assert_eq!(m.timer.duration, 180_000);
        assert!(!m.timer_mode(false), "pas de changement de mode en route");
        assert!(m.check(now_ms() + 180_001));
        m.timer_minute();
        assert_eq!((m.timer.state(), m.timer.duration, m.alerts.len()), (TimerState::Running, 60_000, 0));
        m.set("timerPill", true);
        assert_eq!(m.store.load("settings").unwrap()["timerPill"], true);
        m.set("accent", "rose");
        m.set("width", 5000);
        assert_eq!((m.settings.accent_name, m.settings.width, m.settings.timer_pill), ("rose", 1200.0, true));
    }

    #[test]
    fn minuteur() {
        let mut t = Timer::read(None);
        assert_eq!((t.state(), t.card(0).0.as_str()), (TimerState::Idle, "05:00"));
        t.start(1000);
        assert_eq!(t.card(1001).0, "05:00", "arrondi au-dessus");
        assert_eq!(t.card(62_000).0, "03:59");
        t.pause(61_000);
        assert_eq!((t.state(), t.remaining(999_999)), (TimerState::Paused, 240_000));
        t.start(0);
        assert!(!t.check(239_999) && t.check(240_000));
        assert_eq!(t.state(), TimerState::Ringing);
        assert_eq!(fmt_clock(3_909_000, true), "1:05:09");
        assert_eq!(fmt_duration(4_800_000), "1 h 20 min");
    }
}
