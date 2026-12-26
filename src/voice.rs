//! Commande vocale : dire « Aeria » ouvre la pilule, la phrase suivante part à
//! l'assistante. Le micro est lu en continu, découpé en phrases par un détecteur d'énergie, et seules les phrases
//! sont transcrites, hors ligne, par whisper.cpp (modèle base, small ou medium, téléchargé à la demande). Aucun son
//! n'est enregistré ni envoyé.
//!
//! Sous Windows, un moteur en ligne remplace whisper (réglage `voiceEngine = groq`, fil `worker_windows`) : « Aeria »
//! est repéré sur ce PC par la reconnaissance de Windows dans une liste de mots (`winspeech`, hors ligne), puis la
//! phrase qui suit est enregistrée et transcrite par Whisper large v3 chez Groq (`groq`, clé du mode Gratuit). La
//! dictée en ligne de Windows n'est pas utilisée : elle échoue (« Unknown ») hors d'une appli empaquetée.
//!
//! Deux fils : la capture du micro découpe le son ; le « worker » transcrit les phrases une à une. Démarrer, arrêter
//! et changer de modèle se font depuis le fil de la fenêtre (`Voice`), qui reçoit aussi la fin des téléchargements.

use crate::feed::{Feed, News};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering::SeqCst};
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
    /// moteur en ligne : « Aeria » par Windows, la commande par Groq
    online: AtomicBool,
    /// dossier des clés API (clé Groq)
    keys: PathBuf,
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
    fn win(&self) -> bool {
        cfg!(windows) && self.online.load(SeqCst)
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

#[cfg(windows)]
mod winspeech {
    //! Reconnaissance de Windows (`Windows.Media.SpeechRecognition`, dictée) : la même que Win+H. Elle lit le micro
    //! elle-même et envoie le son au service en ligne de Microsoft (case « Reconnaissance vocale en ligne »).
    use std::time::{Duration, Instant};
    use windows::core::HSTRING;
    use windows::Media::SpeechRecognition::*;
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
    use windows_future::{AsyncStatus, IAsyncOperation};

    /// La case « Reconnaissance vocale en ligne » est décochée (HRESULT_FROM_SPEECH 0x80045509).
    const PRIVACY: i32 = 0x80045509u32 as i32;

    fn span(d: Duration) -> windows_time::TimeSpan {
        windows_time::TimeSpan { duration: d.as_nanos() as i64 / 100 }
    }

    /// Attend `op` en surveillant `stop` ; `None` si annulé ou trop long.
    fn wait<T: windows_core::RuntimeType + 'static>(op: &IAsyncOperation<T>, until: Instant, stop: &dyn Fn() -> bool) -> Option<windows_core::Result<T>> {
        loop {
            match op.Status() {
                Ok(AsyncStatus::Started) => {}
                Ok(_) => return Some(op.GetResults()),
                Err(e) => return Some(Err(e)),
            }
            if stop() || Instant::now() > until {
                let _ = op.Cancel();
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn explain(e: &windows_core::Error) -> String {
        if e.code().0 == PRIVACY {
            return "Active « Reconnaissance vocale en ligne » dans Paramètres › Confidentialité et sécurité › Voix, ou choisis Whisper.".into();
        }
        format!("Reconnaissance de Windows indisponible ({}).", e.message())
    }

    fn status_text(s: SpeechRecognitionResultStatus) -> &'static str {
        match s {
            SpeechRecognitionResultStatus::TopicLanguageNotSupported => "La langue vocale de Windows ne permet pas la dictée : installe le français dans Paramètres › Heure et langue › Voix.",
            SpeechRecognitionResultStatus::NetworkFailure => "Reconnaissance de Windows : pas de réseau.",
            SpeechRecognitionResultStatus::MicrophoneUnavailable => "Micro indisponible pour Windows (coupé, ou refusé dans Confidentialité › Microphone).",
            SpeechRecognitionResultStatus::AudioQualityFailure => "Son trop mauvais pour la reconnaissance de Windows.",
            SpeechRecognitionResultStatus::PauseLimitExceeded => "Reconnaissance de Windows : pause trop longue.",
            _ => "La reconnaissance de Windows a échoué.",
        }
    }

    /// Mots qui réveillent Aeria. Une liste fixe est reconnue sur le PC, sans réseau, par le moteur local de Windows.
    const WAKE: [&str; 5] = ["Aeria", "Aéria", "Hey Aeria", "OK Aeria", "Dis Aeria"];

    /// Écoute d'« Aeria » par Windows (liste de mots, hors ligne).
    pub struct Wake {
        rec: SpeechRecognizer,
    }

    impl Wake {
        pub fn new() -> Result<Wake, String> {
            let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
            let rec = SpeechRecognizer::new().map_err(|e| explain(&e))?;
            let words: Vec<HSTRING> = WAKE.iter().map(|w| HSTRING::from(*w)).collect();
            let list = SpeechRecognitionListConstraint::Create(&windows::Foundation::Collections::IIterable::<HSTRING>::from(words)).map_err(|e| explain(&e))?;
            rec.Constraints().and_then(|c| c.Append(&list)).map_err(|e| explain(&e))?;
            let far = Instant::now() + Duration::from_secs(15);
            let compiled = wait(&rec.CompileConstraintsAsync().map_err(|e| explain(&e))?, far, &|| false)
                .ok_or("La reconnaissance de Windows ne répond pas.")?
                .map_err(|e| explain(&e))?;
            let st = compiled.Status().map_err(|e| explain(&e))?;
            if st != SpeechRecognitionResultStatus::Success {
                return Err(status_text(st).into());
            }
            if let Ok(t) = rec.Timeouts() {
                let _ = t.SetInitialSilenceTimeout(span(Duration::from_secs(60)));
                let _ = t.SetEndSilenceTimeout(span(Duration::from_millis(250)));
            }
            Ok(Wake { rec })
        }

        /// Attend une phrase : `Ok(true)` si c'était « Aeria », `Ok(false)` pour toute autre phrase, un silence ou un
        /// arrêt demandé par `stop`.
        pub fn listen(&self, stop: &dyn Fn() -> bool) -> Result<bool, String> {
            let op = self.rec.RecognizeAsync().map_err(|e| explain(&e))?;
            let Some(r) = wait(&op, Instant::now() + Duration::from_secs(90), stop) else { return Ok(false) };
            let res = r.map_err(|e| explain(&e))?;
            let st = res.Status().map_err(|e| explain(&e))?;
            let conf = res.Confidence().unwrap_or(SpeechRecognitionConfidence::Rejected);
            if super::debug() {
                let text = res.Text().map(|t| t.to_string_lossy()).unwrap_or_default();
                eprintln!("[voice] éveil Windows : {st:?} « {text} » {conf:?} ({:.2})", res.RawConfidence().unwrap_or(0.0));
            }
            match st {
                SpeechRecognitionResultStatus::Success => Ok(conf == SpeechRecognitionConfidence::High || conf == SpeechRecognitionConfidence::Medium),
                SpeechRecognitionResultStatus::UserCanceled | SpeechRecognitionResultStatus::TimeoutExceeded | SpeechRecognitionResultStatus::PauseLimitExceeded => Ok(false),
                // bruit, son trop faible… : on réécoute
                SpeechRecognitionResultStatus::AudioQualityFailure | SpeechRecognitionResultStatus::Unknown => Ok(false),
                st => Err(status_text(st).into()),
            }
        }
    }

    impl Drop for Wake {
        fn drop(&mut self) {
            let _ = self.rec.Close();
        }
    }
}

#[cfg(not(windows))]
mod winspeech {
    pub struct Wake;
    impl Wake {
        pub fn new() -> Result<Wake, String> {
            Err("La reconnaissance de Windows n'existe pas sur ce système.".into())
        }
        pub fn listen(&self, _: &dyn Fn() -> bool) -> Result<bool, String> {
            Ok(false)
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

/// Transcription d'une phrase par Whisper chez Groq (API compatible OpenAI), avec la clé du mode Gratuit.
mod groq {
    use crate::http::End;

    pub const NO_KEY: &str = "Ajoute une clé Groq dans Réglages › Aeria (mode Gratuit) pour la voix en ligne.";
    const MODEL: &str = "whisper-large-v3";

    /// WAV 16 kHz mono 16 bits.
    pub fn wav(pcm: &[f32]) -> Vec<u8> {
        let data = (pcm.len() * 2) as u32;
        let mut w = Vec::with_capacity(44 + data as usize);
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes()); // PCM
        w.extend_from_slice(&1u16.to_le_bytes()); // mono
        w.extend_from_slice(&16000u32.to_le_bytes());
        w.extend_from_slice(&32000u32.to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&data.to_le_bytes());
        for &v in pcm {
            w.extend_from_slice(&((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
        w
    }

    /// Corps `multipart/form-data` de la requête.
    pub fn body(boundary: &str, pcm: &[f32]) -> Vec<u8> {
        let mut b = Vec::new();
        for (name, value) in [("model", MODEL), ("language", "fr"), ("response_format", "json"), ("temperature", "0"), ("prompt", "Aeria.")] {
            b.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
        }
        b.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"phrase.wav\"\r\nContent-Type: audio/wav\r\n\r\n").as_bytes());
        b.extend_from_slice(&wav(pcm));
        b.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        b
    }

    /// Message d'erreur de l'API (`{"error":{"message":…}}`), s'il y en a un.
    fn message(body: &str) -> Option<String> {
        let v: serde_json::Value = serde_json::from_str(body).ok()?;
        v["error"]["message"].as_str().map(|m| m.chars().take(160).collect())
    }

    pub fn transcribe(key: &str, pcm: &[f32], stop: &crate::stop::Stop) -> Result<String, String> {
        let boundary = "aeria-voix-5d1c8e2b";
        let headers = format!("authorization: Bearer {key}\r\ncontent-type: multipart/form-data; boundary={boundary}\r\n");
        let mut out = String::new();
        let end = crate::http::stream("api.groq.com", "POST", "/openai/v1/audio/transcriptions", &headers, &body(boundary, pcm), stop, |l| out.push_str(&l));
        match end {
            End::Done => {
                let v: serde_json::Value = serde_json::from_str(&out).map_err(|_| "Réponse de Groq illisible.".to_string())?;
                Ok(v["text"].as_str().unwrap_or("").trim().to_string())
            }
            End::Cancelled => Ok(String::new()),
            End::Status(401 | 403, _) => Err("Clé Groq refusée : vérifie-la dans Réglages › Aeria.".into()),
            End::Status(429, _) => Err("Quota gratuit de Groq atteint : réessaie dans un moment.".into()),
            End::Status(code, body) => Err(match message(&body) {
                Some(m) => format!("Groq a refusé la phrase ({code}) : {m}"),
                None => format!("Groq a refusé la phrase ({code})."),
            }),
            End::Network(_) => Err("Groq injoignable : vérifie la connexion.".into()),
        }
    }
}

// ------------------------------------------------------------------ « Dis-le, c'est écrit » (`crate::write`)

/// Y a-t-il une voix ? Au moins 200 ms nettement au-dessus du bruit de fond.
fn has_voice(s: &[i16]) -> bool {
    let rms = |f: &[i16]| (f.iter().map(|&v| v as f64 * v as f64).sum::<f64>() / f.len() as f64).sqrt();
    let mut all: Vec<f64> = s.chunks_exact(FRAME).map(rms).collect();
    if all.is_empty() {
        return false;
    }
    all.sort_by(f64::total_cmp);
    let floor = all[all.len() / 10].min(60.0);
    all.iter().filter(|&&r| r > (floor * 3.0).max(45.0)).count() >= 10
}

/// Enregistre tant que `go` ; vide si personne n'a parlé. `level` : niveau du micro (0 à 1, bits d'un `f32`).
pub fn record(level: &Arc<AtomicU32>, go: &dyn Fn() -> bool) -> Result<Vec<f32>, String> {
    let got: Arc<Mutex<Vec<i16>>> = Arc::default();
    let capture = {
        let (got, level) = (got.clone(), level.clone());
        mic::start(Box::new(move |s: &[i16]| {
            let rms = (s.iter().map(|&v| v as f64 * v as f64).sum::<f64>() / s.len().max(1) as f64).sqrt();
            // Échelle logarithmique : une voix faible (rms 100) doit déjà faire bouger les barres.
            level.store((((rms / 25.0).max(1.0).ln() / 4.0).min(1.0) as f32).to_bits(), SeqCst);
            got.lock().unwrap().extend_from_slice(s);
        }))?
    };
    while go() {
        std::thread::sleep(Duration::from_millis(15));
    }
    std::thread::sleep(Duration::from_millis(130)); // le micro livre le son par blocs de 100 ms
    drop(capture);
    let s = std::mem::take(&mut *got.lock().unwrap());
    if debug() {
        eprintln!("[voice] consigne : {} ms, voix : {}", s.len() / 16, has_voice(&s));
    }
    Ok(if has_voice(&s) { to_float(&s) } else { Vec::new() })
}

/// Transcription par Groq ; vide si ce n'est que du bruit.
pub fn hear(key: &str, pcm: &[f32], stop: &crate::stop::Stop) -> Result<String, String> {
    let t = groq::transcribe(key, pcm, stop)?;
    Ok(if is_noise(&t) { String::new() } else { t })
}

/// La commande, dite après « Aeria » ou après le bouton micro : le micro découpe la phrase, Whisper chez Groq la
/// transcrit. Bloque jusqu'à la fin de la transcription, un silence de 8 s, une annulation ou l'arrêt de l'écoute.
fn command_groq(sh: &Arc<Shared>) {
    let cancel0 = sh.cancel_req.load(SeqCst);
    let stopped = || sh.stop.load(SeqCst) || sh.cancel_req.load(SeqCst) != cancel0;
    let end = |state: &'static str, msg: &str| {
        sh.awake.store(false, SeqCst);
        sh.post(state, None, msg, "");
    };
    let Some(key) = crate::keys::get(&sh.keys, "groq") else { return end("error", groq::NO_KEY) };
    let got: Arc<Mutex<Option<Vec<f32>>>> = Arc::new(Mutex::new(None));
    let speaking = Arc::new(AtomicBool::new(false));
    let capture = {
        let (got, speaking) = (got.clone(), speaking.clone());
        // Micro tout juste ouvert : un plancher bas pour ne pas rater le début d'une voix faible ; il s'ajuste vite.
        let mut seg = Segmenter { floor: 25.0, ..Segmenter::new() };
        mic::start(Box::new(move |s: &[i16]| {
            if got.lock().unwrap().is_some() {
                return;
            }
            seg.feed(s, END_AWAKE, &mut |pcm| *got.lock().unwrap() = Some(pcm));
            speaking.store(seg.speaking, SeqCst);
        }))
    };
    let capture = match capture {
        Ok(c) => c,
        Err(e) => return end("error", &e),
    };
    sh.awake.store(true, SeqCst);
    sh.post("awake", None, "", "");
    let mut until = Instant::now() + AWAKE_WINDOW;
    let pcm = loop {
        if stopped() {
            break None;
        }
        if let Some(p) = got.lock().unwrap().take() {
            break Some(p);
        }
        if speaking.load(SeqCst) {
            until = until.max(Instant::now() + Duration::from_secs(3));
        }
        if Instant::now() > until {
            break None;
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    drop(capture);
    let Some(pcm) = pcm else { return end("idle", "") };
    sh.post("working", None, "", "");
    let t0 = Instant::now();
    let r = groq::transcribe(&key, &pcm, &Default::default());
    if debug() {
        eprintln!("[voice] Groq ({} ms de son, {} ms) : {r:?}", pcm.len() / 16, t0.elapsed().as_millis());
    }
    if stopped() {
        return end("idle", "");
    }
    match r {
        Ok(t) if !is_noise(&trim_lead(&t)) => deliver(sh, &trim_lead(&t)),
        Ok(_) => end("idle", ""),
        Err(e) => end("error", &e),
    }
}

fn finish(sh: &Shared) {
    *sh.loaded.lock().unwrap() = None;
    sh.awake.store(false, SeqCst);
    sh.early_wake.store(false, SeqCst);
    sh.queue.lock().unwrap().clear();
    sh.running.store(false, SeqCst);
}

/// Fil d'écoute du moteur en ligne : « Aeria » repéré par Windows sur ce PC, la commande transcrite par Groq.
fn worker_windows(sh: Arc<Shared>) {
    if sh.one_shot.load(SeqCst) {
        command_groq(&sh); // bouton micro, réveil coupé : une phrase et on referme
    } else {
        sh.post("loading", None, "", "");
        let mut failed = false;
        let mut first = true;
        while !sh.stop.load(SeqCst) {
            let listen0 = sh.listen_req.load(SeqCst);
            let asked = || sh.listen_req.load(SeqCst) != listen0;
            // L'écoute d'« Aeria » est recréée à chaque phrase (30 ms) et fermée pendant la commande.
            let heard = winspeech::Wake::new().and_then(|wake| {
                if first {
                    first = false;
                    sh.post("idle", None, "", "");
                }
                wake.listen(&|| sh.stop.load(SeqCst) || asked())
            });
            match heard {
                Ok(heard) if heard || asked() => {
                    if !sh.stop.load(SeqCst) {
                        command_groq(&sh);
                    }
                    failed = false;
                }
                Ok(_) if failed => {
                    failed = false;
                    sh.post("idle", None, "", "");
                }
                Ok(_) => {}
                Err(e) => {
                    // micro débranché… : on le dit et on réessaie dans 3 s
                    if !failed {
                        sh.post("error", None, &e, "");
                    }
                    failed = true;
                    first = false;
                    let until = Instant::now() + Duration::from_secs(3);
                    while Instant::now() < until && !sh.stop.load(SeqCst) && !asked() {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            }
        }
    }
    finish(&sh);
    if sh.one_shot.swap(false, SeqCst) && !sh.stop.load(SeqCst) && !sh.want.load(SeqCst) {
        sh.post("off", None, "", "");
    }
}

fn worker(sh: Arc<Shared>) {
    if sh.win() {
        return worker_windows(sh);
    }
    sh.post("loading", None, "", "");
    let model = sh.selected();
    *sh.loaded.lock().unwrap() = Some(model.id);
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
    pub fn new(feed: Feed, keys: PathBuf) -> Voice {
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
                online: AtomicBool::new(false),
                keys,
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
        if !present(sh.selected()) && !sh.win() {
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

    /// Réglage « voiceEngine » (`online` : « Aeria » par Windows, la commande par Groq) : l'écoute est relancée.
    pub fn set_engine(&mut self, online: bool) {
        if self.sh.online.swap(online, SeqCst) == online {
            return;
        }
        if self.running() {
            self.stop();
            self.sh.one_shot.store(false, SeqCst);
            if self.sh.want.load(SeqCst) {
                self.start();
            } else {
                self.sh.post("off", None, "", "");
            }
        } else if self.sh.want.load(SeqCst) {
            self.start(); // whisper sans modèle → Windows : l'écoute peut démarrer
        } else {
            self.status();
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
        if self.sh.win() {
            return; // le moteur Windows n'utilise pas de modèle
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
            let state = if present(sh.selected()) || sh.win() { "off" } else { "nomodel" };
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
        if sh.want.load(SeqCst) && !self.running() && !present(sh.selected()) && !sh.win() {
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

    /// La liste « Aeria » se compile-t-elle (moteur local) ? (`cargo test windows_wake -- --ignored --nocapture`)
    /// Coupe l'écoute au bout de 0,3 s.
    #[test]
    #[ignore]
    fn windows_wake() {
        let t0 = Instant::now();
        let wake = winspeech::Wake::new();
        println!("liste compilée en {} ms : {}", t0.elapsed().as_millis(), wake.is_ok());
        let wake = wake.unwrap();
        let t1 = Instant::now();
        let r = wake.listen(&|| t1.elapsed() > Duration::from_millis(300));
        println!("écoute : {r:?} en {} ms", t1.elapsed().as_millis());
        assert_eq!(r, Ok(false));
    }

    /// Vrai appel à Groq avec un WAV 16 kHz mono (`AERIA_TEST_WAV`) et la clé du dossier `AERIA_TEST_KEYS` :
    /// `cargo test groq_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn groq_live() {
        let wav = std::fs::read(std::env::var("AERIA_TEST_WAV").unwrap()).unwrap();
        let at = wav.windows(4).position(|w| w == b"data").unwrap() + 8;
        let pcm: Vec<f32> = wav[at..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
        let key = crate::keys::get(std::path::Path::new(&std::env::var("AERIA_TEST_KEYS").unwrap()), "groq").unwrap();
        let t0 = Instant::now();
        let r = groq::transcribe(&key, &pcm, &Default::default());
        println!("{} ms de son → {r:?} en {} ms", pcm.len() / 16, t0.elapsed().as_millis());
        assert!(r.is_ok());
    }

    #[test]
    fn groq_body() {
        let pcm = vec![0.5f32; 16000];
        let w = groq::wav(&pcm);
        assert_eq!(w.len(), 44 + 32000);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 32000);
        let b = groq::body("B", &pcm);
        let head = String::from_utf8_lossy(&b[..400]);
        assert!(head.starts_with("--B\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\nwhisper-large-v3\r\n"));
        assert!(head.contains("name=\"language\"\r\n\r\nfr\r\n"));
        assert!(b.ends_with(b"\r\n--B--\r\n"));
    }

    #[test]
    fn voix_faible_ou_silence() {
        let wave = |a: i16, n: usize| (0..n).map(move |i| if i % 2 == 0 { a } else { -a });
        assert!(!has_voice(&[]));
        assert!(!has_voice(&wave(12, RATE).collect::<Vec<_>>()));
        // Micro de portable : 10 au repos, 110 en parlant.
        assert!(has_voice(&wave(10, RATE).chain(wave(110, RATE)).collect::<Vec<_>>()));
        assert!(has_voice(&wave(3000, RATE).collect::<Vec<_>>())); // parlé du début à la fin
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
