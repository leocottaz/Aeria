//! Commande vocale : dire « Aeria » ouvre la pilule, la phrase suivante part à
//! l'assistante. Le micro est lu en continu, découpé en phrases par un détecteur d'énergie, et seules les phrases
//! sont transcrites, hors ligne, par whisper.cpp (modèle base, small ou medium, téléchargé à la demande). Aucun son
//! n'est enregistré ni envoyé.
//!
//! Deux fils : la capture du micro découpe le son ; le « worker » transcrit les phrases une à une. Démarrer, arrêter
//! et changer de modèle se font depuis le fil de la fenêtre (`Voice`), qui reçoit aussi la fin des téléchargements.

use crate::feed::{Feed, News};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Modèles proposés (conversions quantifiées de whisper.cpp, Hugging Face ggerganov/whisper.cpp). Taille et
/// SHA-256 sont figés : un fichier différent est refusé.
pub struct ModelInfo {
    pub id: &'static str,
    file: &'static str,
    sha256: &'static str,
    bytes: u64,
}
pub const MODELS: [ModelInfo; 3] = [
    ModelInfo { id: "base", file: "ggml-base-q5_1.bin", sha256: "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898", bytes: 59707625 },
    ModelInfo { id: "small", file: "ggml-small-q5_1.bin", sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb", bytes: 190085487 },
    ModelInfo { id: "medium", file: "ggml-medium-q5_0.bin", sha256: "19fea4b380c3a618ec4723c3eef2eb785ffba0d0538cf43f8f235e7b3b34220f", bytes: 539212467 },
];
const MODEL_HOST: &str = "huggingface.co";
const MODEL_PATH: &str = "/ggerganov/whisper.cpp/resolve/main/";

fn find_model(id: &str) -> Option<&'static ModelInfo> {
    MODELS.iter().find(|m| m.id == id)
}

const RATE: usize = 16000;
const FRAME: usize = RATE / 50; // 20 ms
const PRE_ROLL: usize = 15; // 300 ms gardées avant le début détecté
const MIN_THRESHOLD: f64 = 80.0; // rms minimal d'une voix
const START_FRAMES: i32 = 4; // 80 ms de voix d'affilée pour déclencher
const MIN_VOICED: i32 = 12; // moins de 240 ms de voix : bruit
const END_IDLE: i32 = 35; // 700 ms de silence ferment une phrase
const END_AWAKE: i32 = 55; // 1,1 s pendant une commande
const MAX_SAMPLES: usize = 12 * RATE;
const MIN_SAMPLES: usize = 11 * RATE / 10; // whisper refuse moins d'une seconde
const AWAKE_WINDOW: Duration = Duration::from_secs(8);
const WAKE_DRAFT: usize = RATE;
const DRAFT_STEP: usize = RATE / 2;
const DRAFT_EVERY: Duration = Duration::from_millis(300);

fn debug() -> bool {
    std::env::var_os("AERIA_DEBUG").is_some()
}

/// Où vivent les modèles : ceux de la version C++ sont repris tels quels (rien à retélécharger).
pub fn model_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("AERIA_DATA") {
        return PathBuf::from(d).join("models");
    }
    #[cfg(windows)]
    let base = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Aeria");
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"))
        .join("aeria");
    base.join("models")
}
fn path_of(m: &ModelInfo) -> PathBuf {
    model_dir().join(m.file)
}
fn present(m: &ModelInfo) -> bool {
    path_of(m).exists()
}
/// Modèles déjà sur ce PC.
pub fn downloaded() -> Vec<&'static str> {
    MODELS.iter().filter(|m| present(m)).map(|m| m.id).collect()
}

// ------------------------------------------------------------------ messages vers l'interface

/// État de l'écoute (`{"t":"voice", …}` de la version C++).
#[derive(Clone, Debug, Default)]
pub struct Msg {
    /// off, nomodel, downloading, loading, idle, awake, working, error, heard, partial
    pub state: &'static str,
    pub pct: Option<u8>,
    pub msg: String,
    pub text: String,
    pub models: Vec<&'static str>,
    /// modèle en cours de téléchargement
    pub model: &'static str,
}

struct Shared {
    feed: Feed,
    stop: AtomicBool,
    want: AtomicBool,
    running: AtomicBool,
    downloading: AtomicBool,
    awake: AtomicBool,
    one_shot: AtomicBool,
    early_wake: AtomicBool,
    partial_running: AtomicBool,
    abort_partial: AtomicBool,
    notch: AtomicBool,
    listen_req: AtomicI64,
    cancel_req: AtomicI64,
    queue: Mutex<VecDeque<Vec<f32>>>,
    wake: Condvar,
    model: Mutex<&'static ModelInfo>,
    loaded: Mutex<Option<&'static str>>,
    download_id: Mutex<&'static str>,
    last: Mutex<Option<Msg>>,
}

impl Shared {
    fn post(&self, state: &'static str, pct: Option<u8>, msg: &str, text: &str) {
        // L'encoche suit l'écoute : ouverte tant qu'on attend ou transcrit la commande.
        let listening = state == "awake" || state == "working";
        if state != "partial" && self.notch.swap(listening, SeqCst) != listening {
            self.feed.send(News::Listening(listening));
        }
        let m = Msg {
            state,
            pct,
            msg: msg.into(),
            text: text.into(),
            models: downloaded(),
            model: if state == "downloading" { *self.download_id.lock().unwrap() } else { "" },
        };
        if text.is_empty() {
            *self.last.lock().unwrap() = Some(m.clone());
        }
        self.feed.send(News::Voice(m));
    }
    fn selected(&self) -> &'static ModelInfo {
        *self.model.lock().unwrap()
    }
    fn enqueue(&self, pcm: Vec<f32>) {
        let mut q = self.queue.lock().unwrap();
        if self.partial_running.load(SeqCst) {
            self.abort_partial.store(true, SeqCst); // la phrase finale est prête : on abandonne le brouillon
        }
        if q.len() >= 3 {
            q.pop_front();
        }
        q.push_back(pcm);
        drop(q);
        self.wake.notify_one();
    }
}

// ------------------------------------------------------------------ découpage en phrases

/// Détecteur d'énergie : une phrase commence après 80 ms de voix et finit après un silence. Le seuil suit le
/// bruit de fond.
struct Segmenter {
    frame: [i16; FRAME],
    fill: usize,
    pre: VecDeque<Vec<i16>>,
    utt: Vec<i16>,
    speaking: bool,
    run: i32,
    voiced: i32,
    silence: i32,
    floor: f64,
}

impl Segmenter {
    fn new() -> Segmenter {
        Segmenter { frame: [0; FRAME], fill: 0, pre: VecDeque::new(), utt: Vec::new(), speaking: false, run: 0, voiced: 0, silence: 0, floor: 100.0 }
    }

    fn snapshot(&self) -> Vec<f32> {
        if !self.speaking || self.voiced < MIN_VOICED {
            return Vec::new();
        }
        to_float(&self.utt)
    }

    fn feed(&mut self, s: &[i16], end_frames: i32, emit: &mut dyn FnMut(Vec<f32>)) {
        for &v in s {
            self.frame[self.fill] = v;
            self.fill += 1;
            if self.fill == FRAME {
                self.fill = 0;
                self.step(end_frames, emit);
            }
        }
    }

    fn step(&mut self, end_frames: i32, emit: &mut dyn FnMut(Vec<f32>)) {
        let energy: f64 = self.frame.iter().map(|&v| v as f64 * v as f64).sum();
        let rms = (energy / FRAME as f64).sqrt();
        let loud = rms > (self.floor * 3.0).max(MIN_THRESHOLD);
        if !self.speaking {
            // Le plancher descend vite mais ne monte que lentement.
            if !loud {
                let (k, j) = if rms < self.floor { (0.95, 0.05) } else { (0.995, 0.005) };
                self.floor = (k * self.floor + j * rms).clamp(20.0, 2000.0);
            }
            self.pre.push_back(self.frame.to_vec());
            if self.pre.len() > PRE_ROLL {
                self.pre.pop_front();
            }
            self.run = if loud { self.run + 1 } else { 0 };
            if self.run >= START_FRAMES {
                self.speaking = true;
                self.voiced = self.run;
                self.silence = 0;
                for f in self.pre.drain(..) {
                    self.utt.extend_from_slice(&f);
                }
            }
            return;
        }
        self.utt.extend_from_slice(&self.frame);
        if loud {
            self.silence = 0;
            self.voiced += 1;
        } else {
            self.silence += 1;
        }
        if self.silence >= end_frames || self.utt.len() >= MAX_SAMPLES {
            let utt = std::mem::take(&mut self.utt);
            let voiced = self.voiced;
            self.speaking = false;
            self.run = 0;
            self.voiced = 0;
            self.silence = 0;
            if debug() {
                eprintln!("[voice] phrase finie : {} ms, {voiced} images de voix, plancher {:.0}", utt.len() / 16, self.floor);
            }
            if voiced >= MIN_VOICED {
                emit(to_float(&utt));
            }
        }
    }
}

/// Niveau : les micros de portable sont souvent faibles, whisper préfère un signal franc.
fn to_float(utt: &[i16]) -> Vec<f32> {
    let peak = utt.iter().map(|&v| (v as i32).abs()).max().unwrap_or(1).max(1);
    let gain = (0.9 * 32768.0 / peak as f32).min(8.0);
    utt.iter().map(|&v| (v as f32 * gain / 32768.0).clamp(-1.0, 1.0)).collect()
}

// ------------------------------------------------------------------ « Aeria »

/// Minuscules sans accents ; les autres caractères non ASCII sont ignorés.
fn fold(w: &str) -> String {
    let mut out = String::new();
    for c in w.chars() {
        let m = match c {
            'à' | 'â' | 'ä' | 'À' | 'Â' => "a",
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' => "e",
            'î' | 'ï' | 'Î' => "i",
            'ô' | 'ö' | 'Ô' => "o",
            'ù' | 'û' | 'ü' | 'Ù' | 'Û' => "u",
            'ç' | 'Ç' => "c",
            'œ' => "oe",
            c if c.is_ascii() => {
                out.push(c.to_ascii_lowercase());
                continue;
            }
            _ => continue,
        };
        out.push_str(m);
    }
    out
}

fn distance(a: &[u8], b: &[u8]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + usize::from(a[i - 1] != b[j - 1]));
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Une lettre d'écart au plus, ou deux si le mot commence par une voyelle et finit en « a » ou garde « ria ».
fn looks_like_aeria(key: &str, max: usize) -> bool {
    if !(4..=7).contains(&key.len()) {
        return false;
    }
    let d = distance(key.as_bytes(), b"aeria");
    if d <= max {
        return true;
    }
    d == 2 && "aeiouy".contains(&key[..1]) && (key.ends_with('a') || key.contains("ria"))
}

fn word_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c >= 0x80
}

/// Sans ponctuation ni espaces de tête, ni espaces de fin.
fn trim_lead(s: &str) -> String {
    let i = s.bytes().position(word_byte).unwrap_or(s.len());
    s[i..].trim_end().to_string()
}

/// Bruit transcrit, ou phrases que whisper invente sur du silence.
fn is_noise(text: &str) -> bool {
    let t = fold(text);
    t.len() < 2 || ["sous-titr", "soustitr", "amara", "merci d'avoir regarde", "merci davoir regarde"].iter().any(|j| t.contains(j))
}

/// Cherche « Aeria » (ou une variante de transcription) parmi les trois premiers mots ; renvoie ce qui suit.
pub fn find_wake_word(text: &str) -> Option<String> {
    let b = text.as_bytes();
    let mut words: Vec<(String, usize)> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !word_byte(b[i]) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < b.len() && word_byte(b[j]) {
            j += 1;
        }
        words.push((fold(&text[i..j]), j));
        i = j;
    }
    // « A U R I A O » : une suite de lettres seules devient un mot.
    let mut k = 0;
    while k + 2 < words.len() {
        let mut run = k;
        while run < words.len() && words[run].0.len() == 1 {
            run += 1;
        }
        if run - k < 3 {
            k += 1;
            continue;
        }
        let joined: String = words[k..run].iter().map(|w| w.0.as_str()).collect();
        let end = words[run - 1].1;
        words[k] = (joined, end);
        words.drain(k + 1..run);
        k += 1;
    }
    for k in 0..words.len().min(3) {
        let hit = looks_like_aeria(&words[k].0, 1);
        let pair = !hit
            && k + 1 < words.len()
            && words[k].0.len() <= 3
            && words[k + 1].0.len() <= 5
            && looks_like_aeria(&format!("{}{}", words[k].0, words[k + 1].0), if words[k + 1].0.ends_with("ria") { 2 } else { 1 });
        if hit || pair {
            return Some(trim_lead(&text[words[if pair { k + 1 } else { k }].1..]));
        }
    }
    None
}

// ------------------------------------------------------------------ transcription

#[cfg(feature = "voice")]
mod whisper {
    use std::ffi::{c_char, c_int, c_void, CString};
    use std::sync::atomic::AtomicBool;

    extern "C" {
        fn aeria_whisper_open(path: *const c_char) -> *mut c_void;
        fn aeria_whisper_close(ctx: *mut c_void);
        fn aeria_whisper_run(ctx: *mut c_void, pcm: *const f32, n: c_int, precise: c_int, beam: c_int, stop: *const c_void, abort: *const c_void, out: *mut c_char, cap: c_int) -> c_int;
    }

    pub struct Ctx(*mut c_void);
    // Le contexte ne sert qu'au fil qui l'a ouvert.
    unsafe impl Send for Ctx {}

    impl Ctx {
        pub fn open(path: &std::path::Path) -> Option<Ctx> {
            let p = CString::new(path.to_string_lossy().as_bytes()).ok()?;
            let c = unsafe { aeria_whisper_open(p.as_ptr()) };
            (!c.is_null()).then_some(Ctx(c))
        }
        pub fn run(&self, pcm: &[f32], precise: bool, beam: bool, stop: &AtomicBool, abort: Option<&AtomicBool>) -> String {
            let mut out = vec![0u8; 4096];
            let abort = abort.map_or(std::ptr::null(), |a| a as *const AtomicBool as *const c_void);
            let n = unsafe {
                aeria_whisper_run(self.0, pcm.as_ptr(), pcm.len() as c_int, precise as c_int, beam as c_int, stop as *const AtomicBool as *const c_void, abort, out.as_mut_ptr() as *mut c_char, out.len() as c_int)
            };
            if n <= 0 {
                return String::new();
            }
            out.truncate(n as usize);
            String::from_utf8_lossy(&out).into_owned()
        }
    }
    impl Drop for Ctx {
        fn drop(&mut self) {
            unsafe { aeria_whisper_close(self.0) }
        }
    }
}

#[cfg(not(feature = "voice"))]
mod whisper {
    use std::sync::atomic::AtomicBool;
    pub struct Ctx;
    impl Ctx {
        pub fn open(_: &std::path::Path) -> Option<Ctx> {
            None
        }
        pub fn run(&self, _: &[f32], _: bool, _: bool, _: &AtomicBool, _: Option<&AtomicBool>) -> String {
            String::new()
        }
    }
}

fn transcribe(ctx: &whisper::Ctx, sh: &Shared, pcm: &mut Vec<f32>, precise: bool, beam: bool, draft: bool) -> String {
    if pcm.len() < MIN_SAMPLES {
        pcm.resize(MIN_SAMPLES, 0.0);
    }
    trim_lead(&ctx.run(pcm, precise, beam, &sh.stop, draft.then_some(&sh.abort_partial)))
}

// ------------------------------------------------------------------ fil d'écoute

fn deliver(sh: &Shared, text: &str) {
    sh.awake.store(false, SeqCst);
    sh.early_wake.store(false, SeqCst);
    sh.post("heard", None, "", text);
    sh.post("idle", None, "", "");
}

fn handle(sh: &Shared, text: &str, awake_until: &mut Instant) {
    if debug() {
        eprintln!("[voice] « {text} »{}", if sh.awake.load(SeqCst) { " (écoute)" } else { "" });
    }
    if is_noise(text) {
        return;
    }
    let named = find_wake_word(text);
    if sh.awake.load(SeqCst) {
        if sh.early_wake.swap(false, SeqCst) {
            let Some(rest) = named else {
                // fausse alerte du direct
                sh.awake.store(false, SeqCst);
                sh.post("idle", None, "", "");
                return;
            };
            if !is_noise(&rest) {
                deliver(sh, &rest);
            }
            return;
        }
        match named {
            Some(rest) if !is_noise(&rest) => deliver(sh, &rest),
            _ => deliver(sh, text),
        }
        return;
    }
    let Some(rest) = named else { return };
    if !is_noise(&rest) {
        deliver(sh, &rest);
    } else {
        sh.awake.store(true, SeqCst);
        *awake_until = Instant::now() + AWAKE_WINDOW;
        sh.post("awake", None, "", "");
    }
}

fn worker(sh: Arc<Shared>) {
    sh.post("loading", None, "", "");
    let model = sh.selected();
    *sh.loaded.lock().unwrap() = Some(model.id);
    let finish = |sh: &Shared| {
        *sh.loaded.lock().unwrap() = None;
        sh.awake.store(false, SeqCst);
        sh.early_wake.store(false, SeqCst);
        sh.queue.lock().unwrap().clear();
        sh.running.store(false, SeqCst);
    };
    let Some(ctx) = whisper::Ctx::open(&path_of(model)) else {
        let msg = if cfg!(feature = "voice") { "Modèle vocal illisible : télécharge-le de nouveau." } else { "Commande vocale absente de cette version." };
        sh.post("error", None, msg, "");
        return finish(&sh);
    };

    let seg = Arc::new(Mutex::new(Segmenter::new()));
    let capture = {
        let (sh, seg) = (sh.clone(), seg.clone());
        let mut zero_run = 0usize;
        let mut reported = false;
        mic::start(Box::new(move |s: &[i16]| {
            zero_run = if s.iter().all(|&v| v == 0) { zero_run + s.len() } else { 0 };
            if zero_run > 5 * RATE && !reported {
                reported = true;
                sh.post("error", None, "Le micro n'envoie aucun son : vérifie qu'il n'est pas coupé ou bloqué dans les paramètres de confidentialité.", "");
            } else if zero_run == 0 && reported {
                reported = false;
                sh.post(if sh.awake.load(SeqCst) { "awake" } else { "idle" }, None, "", "");
            }
            let end = if sh.awake.load(SeqCst) { END_AWAKE } else { END_IDLE };
            seg.lock().unwrap().feed(s, end, &mut |pcm| sh.enqueue(pcm));
        }))
    };
    let capture = match capture {
        Ok(c) => c,
        Err(e) => {
            sh.post("error", None, &e, "");
            drop(ctx);
            return finish(&sh);
        }
    };
    let mut awake_until = Instant::now();
    if sh.one_shot.load(SeqCst) {
        // bouton micro : on écoute tout de suite la commande
        sh.awake.store(true, SeqCst);
        awake_until += AWAKE_WINDOW;
        sh.post("awake", None, "", "");
    } else {
        sh.post("idle", None, "", "");
    }
    let (mut seen_listen, mut seen_cancel) = (sh.listen_req.load(SeqCst), sh.cancel_req.load(SeqCst));
    let mut wake_checked = false;
    let mut draft_len = 0usize;
    let mut draft_shown = String::new();
    let mut last_draft = Instant::now();
    while !sh.stop.load(SeqCst) && !(sh.one_shot.load(SeqCst) && !sh.awake.load(SeqCst)) {
        let mut pcm = {
            let q = sh.queue.lock().unwrap();
            let (mut q, _) = sh.wake.wait_timeout_while(q, Duration::from_millis(250), |q| !sh.stop.load(SeqCst) && q.is_empty()).unwrap();
            if sh.stop.load(SeqCst) {
                break;
            }
            q.pop_front().unwrap_or_default()
        };
        if sh.cancel_req.load(SeqCst) != seen_cancel {
            seen_cancel = sh.cancel_req.load(SeqCst);
            seen_listen = sh.listen_req.load(SeqCst);
            if sh.awake.swap(false, SeqCst) {
                sh.early_wake.store(false, SeqCst);
                sh.post("idle", None, "", "");
                continue;
            }
        }
        if sh.listen_req.load(SeqCst) != seen_listen {
            seen_listen = sh.listen_req.load(SeqCst);
            sh.early_wake.store(false, SeqCst);
            sh.awake.store(true, SeqCst);
            awake_until = Instant::now() + AWAKE_WINDOW;
            sh.post("awake", None, "", "");
        }
        let speaking = seg.lock().unwrap().speaking;
        let awake = sh.awake.load(SeqCst);
        if awake && speaking {
            awake_until = awake_until.max(Instant::now() + Duration::from_secs(3));
        }
        if awake && Instant::now() > awake_until && pcm.is_empty() {
            sh.awake.store(false, SeqCst);
            sh.early_wake.store(false, SeqCst);
            sh.post("idle", None, "", "");
        }
        // Transcription en direct pendant qu'on parle.
        if !speaking {
            wake_checked = false;
            draft_len = 0;
            draft_shown.clear();
        } else if pcm.is_empty() && last_draft.elapsed() >= DRAFT_EVERY {
            let mut snap = seg.lock().unwrap().snapshot();
            let awake = sh.awake.load(SeqCst);
            let wake_draft = !awake && !wake_checked && snap.len() >= WAKE_DRAFT;
            let text_draft = awake && snap.len() >= draft_len + DRAFT_STEP;
            if wake_draft || text_draft {
                wake_checked = true;
                draft_len = snap.len();
                sh.abort_partial.store(false, SeqCst);
                sh.partial_running.store(true, SeqCst);
                let draft = transcribe(&ctx, &sh, &mut snap, awake, false, true);
                sh.partial_running.store(false, SeqCst);
                sh.abort_partial.store(false, SeqCst);
                last_draft = Instant::now();
                if debug() {
                    eprintln!("[voice] brouillon ({} ms) : « {draft} »", draft_len / 16);
                }
                let named = find_wake_word(&draft);
                if wake_draft && named.is_some() {
                    sh.awake.store(true, SeqCst);
                    sh.early_wake.store(true, SeqCst);
                    awake_until = Instant::now() + AWAKE_WINDOW;
                    sh.post("awake", None, "", "");
                }
                let shown = named.unwrap_or(draft);
                if sh.awake.load(SeqCst) && !is_noise(&shown) && shown != draft_shown {
                    draft_shown = shown.clone();
                    sh.post("partial", None, "", &shown);
                }
            }
        }
        if pcm.is_empty() {
            continue;
        }
        let awake = sh.awake.load(SeqCst);
        if awake {
            sh.post("working", None, "", "");
        }
        let t0 = Instant::now();
        let mut text = transcribe(&ctx, &sh, &mut pcm, awake, awake, false);
        if debug() {
            eprintln!("[voice] transcrit en {} ms : « {text} »", t0.elapsed().as_millis());
        }
        // « Aeria, mets un minuteur… » d'une traite : on refait la commande avec soin.
        if !awake && find_wake_word(&text).is_some_and(|r| !is_noise(&r)) {
            text = transcribe(&ctx, &sh, &mut pcm, true, true, false);
        }
        handle(&sh, &text, &mut awake_until);
        if sh.awake.load(SeqCst) {
            awake_until = awake_until.max(Instant::now() + Duration::from_secs(3));
            sh.post("awake", None, "", "");
        }
    }
    drop(capture);
    drop(ctx);
    finish(&sh);
    if sh.one_shot.swap(false, SeqCst) && !sh.stop.load(SeqCst) && !sh.want.load(SeqCst) {
        sh.post("off", None, "", ""); // la phrase du bouton micro est passée : micro refermé
    }
}

// ------------------------------------------------------------------ pilotage (fil de la fenêtre)

pub struct Voice {
    sh: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl Voice {
    pub fn new(feed: Feed) -> Voice {
        let small = find_model("small").unwrap_or(&MODELS[1]);
        Voice {
            sh: Arc::new(Shared {
                feed,
                stop: AtomicBool::new(false),
                want: AtomicBool::new(false),
                running: AtomicBool::new(false),
                downloading: AtomicBool::new(false),
                awake: AtomicBool::new(false),
                one_shot: AtomicBool::new(false),
                early_wake: AtomicBool::new(false),
                partial_running: AtomicBool::new(false),
                abort_partial: AtomicBool::new(false),
                notch: AtomicBool::new(false),
                listen_req: AtomicI64::new(0),
                cancel_req: AtomicI64::new(0),
                queue: Mutex::new(VecDeque::new()),
                wake: Condvar::new(),
                model: Mutex::new(small),
                loaded: Mutex::new(None),
                download_id: Mutex::new(""),
                last: Mutex::new(None),
            }),
            worker: None,
        }
    }

    fn running(&self) -> bool {
        self.sh.running.load(SeqCst)
    }

    fn start(&mut self) {
        let sh = &self.sh;
        if self.running() || sh.downloading.load(SeqCst) {
            return;
        }
        if !present(sh.selected()) {
            return sh.post("nomodel", None, "", "");
        }
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        sh.stop.store(false, SeqCst);
        sh.running.store(true, SeqCst);
        let sh = sh.clone();
        self.worker = std::thread::Builder::new().name("voix".into()).spawn(move || worker(sh)).ok();
        if self.worker.is_none() {
            self.sh.running.store(false, SeqCst);
        }
    }

    fn stop(&mut self) {
        self.sh.stop.store(true, SeqCst);
        self.sh.wake.notify_all();
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        self.sh.running.store(false, SeqCst);
    }

    /// Réglage « voiceWake ».
    pub fn apply(&mut self, enabled: bool) {
        if self.sh.want.swap(enabled, SeqCst) == enabled {
            return;
        }
        if enabled {
            self.sh.one_shot.store(false, SeqCst);
            self.start();
        } else {
            self.stop();
            if !self.sh.downloading.load(SeqCst) {
                self.sh.post("off", None, "", "");
            }
        }
    }

    /// Réglage « voiceModel » : l'écoute est rechargée avec le nouveau modèle.
    pub fn set_model(&mut self, id: &str) {
        let Some(m) = find_model(id) else { return };
        {
            let mut cur = self.sh.model.lock().unwrap();
            if std::ptr::eq(*cur, m) {
                return;
            }
            *cur = m;
        }
        let want = self.sh.want.load(SeqCst);
        if self.running() {
            self.stop();
            self.sh.one_shot.store(false, SeqCst);
            if want {
                self.start();
            } else {
                self.sh.post("off", None, "", "");
            }
        } else if want {
            self.start();
        }
    }

    pub fn status(&self) {
        let sh = &self.sh;
        if sh.downloading.load(SeqCst) {
            return; // la progression arrive d'elle-même
        }
        if !self.running() {
            let state = if present(sh.selected()) { "off" } else { "nomodel" };
            return sh.post(state, None, "", "");
        }
        if let Some(m) = sh.last.lock().unwrap().clone() {
            sh.feed.send(News::Voice(m));
        }
    }

    pub fn download(&mut self, id: &str) {
        let Some(m) = find_model(id) else { return };
        if self.sh.downloading.swap(true, SeqCst) {
            return;
        }
        *self.sh.download_id.lock().unwrap() = m.id;
        let sh = self.sh.clone();
        std::thread::spawn(move || {
            sh.post("downloading", Some(0), "", "");
            let _ = std::fs::create_dir_all(model_dir());
            let mut last = None;
            let r = crate::http::download(MODEL_HOST, &format!("{MODEL_PATH}{}", m.file), &path_of(m), m.bytes + (4 << 20), m.sha256, &mut |pct| {
                if last != Some(pct) {
                    last = Some(pct);
                    sh.post("downloading", Some(pct), "", "");
                }
            });
            sh.downloading.store(false, SeqCst);
            sh.feed.send(News::VoiceDownloaded(r.err()));
        });
    }

    /// Fin d'un téléchargement (fil de la fenêtre).
    pub fn downloaded(&mut self, error: Option<String>) {
        let sh = self.sh.clone();
        if let Some(e) = error {
            sh.post("error", None, &e, "");
        } else if sh.want.load(SeqCst) && !self.running() {
            sh.one_shot.store(false, SeqCst);
            self.start();
        } else if self.running() {
            sh.post(if sh.awake.load(SeqCst) { "awake" } else { "idle" }, None, "", "");
        } else {
            sh.post("off", None, "", "");
        }
    }

    pub fn delete(&mut self, id: &str) {
        let Some(m) = find_model(id) else { return };
        let sh = self.sh.clone();
        if sh.downloading.load(SeqCst) && *sh.download_id.lock().unwrap() == m.id {
            return;
        }
        if self.running() && *sh.loaded.lock().unwrap() == Some(m.id) {
            self.stop();
        }
        let _ = std::fs::remove_file(path_of(m));
        if sh.want.load(SeqCst) && !self.running() && !present(sh.selected()) {
            sh.post("nomodel", None, "", "");
        } else {
            let st = if self.running() { if sh.awake.load(SeqCst) { "awake" } else { "idle" } } else { "off" };
            sh.post(st, None, "", "");
        }
    }

    /// Bouton micro : écoute la prochaine phrase sans attendre « Aeria ».
    pub fn listen(&mut self) {
        let sh = self.sh.clone();
        if self.running() {
            sh.listen_req.fetch_add(1, SeqCst);
            sh.wake.notify_all();
        } else if !sh.downloading.load(SeqCst) {
            sh.one_shot.store(!sh.want.load(SeqCst), SeqCst);
            self.start();
            if !self.running() {
                sh.one_shot.store(false, SeqCst);
            }
        }
    }

    pub fn cancel(&self) {
        self.sh.cancel_req.fetch_add(1, SeqCst);
        self.sh.wake.notify_all();
    }

    /// À la fermeture : arrête le micro et attend la fin du fil d'écoute.
    pub fn shutdown(&mut self) {
        self.sh.want.store(false, SeqCst);
        self.sh.one_shot.store(false, SeqCst);
        self.stop();
    }
}

// ------------------------------------------------------------------ micro

#[cfg(windows)]
mod mic {
    //! Micro par défaut en 16 kHz mono, 16 bits (WinMM) ; le fil de capture appelle `sink` toutes les 100 ms.
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    use std::sync::Arc;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_EVENT};
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};

    const BUFFERS: usize = 6;
    const SAMPLES: usize = 1600;

    pub struct Capture {
        run: Arc<AtomicBool>,
        event: isize,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    struct Raw {
        input: HWAVEIN,
        event: HANDLE,
        headers: Box<[WAVEHDR; BUFFERS]>,
        _data: Vec<Vec<i16>>,
    }
    unsafe impl Send for Raw {}

    pub fn start(mut sink: Box<dyn FnMut(&[i16]) + Send>) -> Result<Capture, String> {
        let fmt = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 1, nSamplesPerSec: 16000, nAvgBytesPerSec: 32000, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0 };
        unsafe {
            let event = CreateEventW(None, false, false, None).map_err(|e| e.to_string())?;
            let mut input = HWAVEIN::default();
            if waveInOpen(Some(&mut input), WAVE_MAPPER, &fmt, Some(event.0 as usize), None, CALLBACK_EVENT) != windows::Win32::Media::MMSYSERR_NOERROR {
                let _ = CloseHandle(event);
                return Err("Aucun micro disponible (ou accès refusé dans les paramètres de confidentialité de Windows).".into());
            }
            let mut data: Vec<Vec<i16>> = (0..BUFFERS).map(|_| vec![0i16; SAMPLES]).collect();
            let mut headers: Box<[WAVEHDR; BUFFERS]> = Box::new(std::mem::zeroed());
            for (h, d) in headers.iter_mut().zip(data.iter_mut()) {
                h.lpData = windows::core::PSTR(d.as_mut_ptr() as *mut u8);
                h.dwBufferLength = (SAMPLES * 2) as u32;
                waveInPrepareHeader(input, h, std::mem::size_of::<WAVEHDR>() as u32);
                waveInAddBuffer(input, h, std::mem::size_of::<WAVEHDR>() as u32);
            }
            let run = Arc::new(AtomicBool::new(true));
            waveInStart(input);
            let raw = Raw { input, event, headers, _data: data };
            let r = run.clone();
            let ev = event.0 as isize;
            let thread = std::thread::Builder::new()
                .name("micro".into())
                .spawn(move || {
                    let mut raw = raw; // tout `Raw` passe au fil, pas seulement ses champs
                    let size = std::mem::size_of::<WAVEHDR>() as u32;
                    while r.load(SeqCst) {
                        let _: WAIT_EVENT = WaitForSingleObject(raw.event, 200);
                        for h in raw.headers.iter_mut() {
                            if h.dwFlags & WHDR_DONE == 0 {
                                continue;
                            }
                            if r.load(SeqCst) && h.dwBytesRecorded > 0 {
                                let s = std::slice::from_raw_parts(h.lpData.0 as *const i16, h.dwBytesRecorded as usize / 2);
                                sink(s);
                            }
                            h.dwBytesRecorded = 0;
                            if r.load(SeqCst) {
                                waveInAddBuffer(raw.input, h, size);
                            }
                        }
                    }
                    waveInStop(raw.input);
                    waveInReset(raw.input);
                    for h in raw.headers.iter_mut() {
                        waveInUnprepareHeader(raw.input, h, size);
                    }
                    waveInClose(raw.input);
                    let _ = CloseHandle(raw.event);
                })
                .map_err(|e| e.to_string())?;
            Ok(Capture { run, event: ev, thread: Some(thread) })
        }
    }

    impl Drop for Capture {
        fn drop(&mut self) {
            self.run.store(false, SeqCst);
            unsafe {
                let _ = SetEvent(HANDLE(self.event as _));
            }
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }
}

#[cfg(not(windows))]
mod mic {
    //! Micro par défaut en 16 kHz mono, 16 bits, lu par `parec` (PulseAudio / PipeWire) ou à défaut `arecord`
    //! (ALSA), ; le fil de capture appelle `sink` toutes les 100 ms.
    use std::io::Read;
    use std::process::{Child, Command, Stdio};

    pub struct Capture {
        child: Child,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    const TOOLS: [&[&str]; 2] = [
        &["parec", "--raw", "--format=s16le", "--rate=16000", "--channels=1", "--latency-msec=40"],
        &["arecord", "-q", "-t", "raw", "-f", "S16_LE", "-r", "16000", "-c", "1"],
    ];

    pub fn start(mut sink: Box<dyn FnMut(&[i16]) + Send>) -> Result<Capture, String> {
        let mut child = None;
        for t in TOOLS {
            if let Ok(c) = Command::new(t[0]).args(&t[1..]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
                child = Some(c);
                break;
            }
        }
        let mut child = child.ok_or("Aucun enregistreur audio : installe pipewire-pulse / pulseaudio-utils (parec) ou alsa-utils (arecord).")?;
        let mut out = child.stdout.take().ok_or("Micro illisible.")?;
        let thread = std::thread::Builder::new()
            .name("micro".into())
            .spawn(move || {
                let mut buf = vec![0u8; 3200];
                loop {
                    // 100 ms entiers ; une fin de flux (processus arrêté) termine le fil.
                    if out.read_exact(&mut buf).is_err() {
                        break;
                    }
                    let s: Vec<i16> = buf.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
                    sink(&s);
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Capture { child, thread: Some(thread) })
    }

    impl Drop for Capture {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wake_word() {
        let cases: [(&str, Option<&str>); 16] = [
            ("Aeria, mets un minuteur.", Some("mets un minuteur.")),
            ("Éria quelle heure est-il", Some("quelle heure est-il")),
            ("Aria ?", Some("")),
            ("ok A éria rappelle-moi", Some("rappelle-moi")),
            ("Maria vient demain", None),
            ("Bonjour, il fait beau", None),
            ("", None),
            ("Hey Aeria !", Some("")),
            ("Aia, Ria.", Some("")),
            ("Il paraît que Aeria viendra demain soir avec nous", None),
            ("a riz et du poulet", None),
            ("À Uriam !", Some("")),
            ("A U R I A O", Some("")),
            ("Il y a eu a b c d", None),
            ("Ariane vient demain", None),
            ("Aurélie arrive", None),
        ];
        for (t, want) in cases {
            assert_eq!(find_wake_word(t).as_deref(), want, "{t}");
        }
        assert!(is_noise("Sous-titrage ST' 501"));
        assert!(!is_noise("mets un minuteur"));
    }

    #[test]
    fn segmenter() {
        let mut s = Segmenter::new();
        let mut got = Vec::new();
        let silence = vec![0i16; RATE];
        let voice: Vec<i16> = (0..RATE).map(|i| if i % 2 == 0 { 3000 } else { -3000 }).collect();
        s.feed(&silence, END_IDLE, &mut |p| got.push(p));
        s.feed(&voice, END_IDLE, &mut |p| got.push(p));
        assert!(got.is_empty());
        s.feed(&silence, END_IDLE, &mut |p| got.push(p));
        assert_eq!(got.len(), 1);
        assert!(got[0].len() >= RATE);
    }
}
