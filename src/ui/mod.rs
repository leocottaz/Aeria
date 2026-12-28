//! Interface du dock, dessinée à chaque image à partir du modèle (pas d'arbre d'éléments à garder en mémoire).
//! Ce fichier : le moteur (transitions, survol, champs de texte, évènements). Les écrans sont dans les modules
//! voisins.

mod aeria;
mod bar;
mod devices;
mod direct;
mod modes_page;
mod listen;
mod update;
mod phone;
mod chat;
mod field;
mod film;
mod friends;
mod low;
mod mini;
mod phone_notes;
mod moment;
mod music;
mod notes;
mod offer;
mod orders;
mod reminders;
mod settings;
mod shelf;
mod tasks;
mod timer;
mod today;
mod tokens;
mod write;
use tokens::{FIELD_RADIUS, SUBTITLE_STYLE, TITLE_STYLE};

use crate::appnotifs::Status;
use crate::chat::{Chat, World};
use crate::engine::Ask;
use crate::gfx::*;
use crate::media::{Do, Source, Track};
use crate::model::{Model, Rec, TimerState};
use crate::note::Tool;
pub use field::Field;
use moment::Moment;
pub use shelf::DropTo;
use std::collections::HashMap;
use std::rc::Rc;

// Marges du verre, hauteur de la barre et débord du halo.
pub const INSET: f32 = 14.0;
pub const BAR_H: f32 = 58.0;
pub const PAD: f32 = 32.0;
pub const MINI_H: f32 = 40.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Hidden,
    Progress,
    Peek,
    Mini,
    /// carte du morceau qui vient de commencer
    Music,
    /// pilule « Je t'écoute… » de la commande vocale
    Listen,
    Bar,
    Panel,
}

impl State {
    pub fn open(self) -> bool {
        matches!(self, State::Bar | State::Panel)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tab {
    Today,
    Reminders,
    Todo,
    Music,
    Notes,
    Timer,
    Settings,
    Chat,
    Shelf,
}

/// Les sept premiers répondent à Ctrl+1…7.
const TABS: [Tab; 9] =
    [Tab::Today, Tab::Reminders, Tab::Todo, Tab::Music, Tab::Notes, Tab::Timer, Tab::Settings, Tab::Chat, Tab::Shelf];

/// Tout ce qu'on peut survoler ou cliquer.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Act {
    Orb,
    Nav(Tab),
    Pin,
    /// bouton micro du champ donné
    Mic(usize),
    UpdCheck,
    UpdReleases,
    UpdInstall,
    UpdLater,
    UpdSkip,
    WhatsNewClose,
    /// film des nouveautés : l'ouvrir depuis les réglages, le reprendre au début, passer au texte et en revenir
    FilmOpen,
    FilmReplay,
    FilmText,
    /// annonce de l'appli Android : l'ouvrir, aller à une étape, fermer, aller au jumelage
    PhoneOpen,
    PhoneStep(usize),
    PhoneClose,
    PhonePair,
    VoiceDownload,
    VoiceDelete,
    PillClose,
    /// fichier de l'étagère : cliqué il s'ouvre, glissé il part ; l'en retirer ; tous ; vider
    ShelfItem(String),
    ShelfDel(String),
    ShelfAll,
    ShelfClear,
    Back,
    Open(Tab),
    Focus(usize),
    AlertSnooze,
    AlertDone,
    /// « OK » de l'alerte du téléphone presque vide
    LowOk,
    /// code reçu par le téléphone
    CodeCopy,
    CodeClose,
    /// boutons de l'alerte du mini-dock (id du rappel, ou « timer »)
    PillDone(String),
    PillSnooze(String),
    /// action proposée pour ce qui vient d'être copié (texte du bouton)
    Offer(&'static str),
    /// bouton de la pastille « Dis-le, c'est écrit »
    Write(&'static str),
    Pill,
    RemDone(String),
    RemSnooze(String),
    TodoDone(String),
    TodoStar(String),
    TodoDel(String),
    /// texte d'une tâche : double-clic pour le modifier
    TodoText(String),
    ClearDone,
    TimerToggle,
    TimerReset,
    TimerOk,
    TimerPlus,
    /// temps limité (vrai) ou illimité
    TimerMode(bool),
    /// durée toute faite, en minutes
    Preset(i64),
    TimerGo,
    PillOption,
    RemDel(String),
    /// charge un rappel dans la saisie pour le modifier ; l'abandonner
    RemEdit(String),
    RemCancel,
    ClearRems,
    RemAdd,
    /// heure toute faite de la saisie d'un rappel
    Chip(usize),
    /// partie du champ date et heure
    When(usize),
    Calendar,
    Month(i32),
    /// jour civil (`clock::day_number`)
    Day(i64),
    Repeat,
    Choose(usize),
    NoteNew,
    NoteOpen(String),
    NoteDel(String),
    NoteBack,
    /// corbeille de la note ouverte : deux clics
    NoteTrash,
    NoteThemes,
    NoteTheme(usize),
    /// choix du dossier de la note ouverte, qui se déplie ; un dossier (`""` = aucun)
    NoteFolders,
    NoteFolder(String),
    FolderNew,
    FolderOpen(String),
    FolderDel(String),
    FolderBack,
    Tool(Tool),
    /// texte de la note ouverte
    Body,
    /// fond de la note ouverte : cache la grille à la souris
    NoteBg,
    /// page des réglages
    Page(usize),
    Dark(bool),
    Accent(usize),
    Mode(i32),
    /// réglage numérique ou oui/non, par son nom dans le fichier
    Slider(&'static str),
    Switch(&'static str),
    /// appli suivie par le lecteur
    Source(Source),
    MusicToggle,
    MusicNext,
    MusicPrev,
    /// ouvre ou ferme la colonne des paroles
    LyricsOpen,
    /// zone des paroles : elles ne défilent plus seules quand la souris y est
    Lyrics,
    /// ligne de paroles synchronisées
    Line(usize),
    /// page web
    Link(&'static str),
    /// bouton de la page Compte (synchro et appareils ; amis)
    Sync(devices::SyncDo),
    Friend(friends::FriendDo),
    Quit,
    /// tout ce qui est derrière un menu ouvert : un clic le ferme
    Shield,
    /// carte : le clic sur son fond ouvre l'écran
    Card(Tab),
    /// ligne : réagit au survol, pas au clic
    Row(String),
    NewChat,
    /// suggestion de l'écran vide
    Suggest(usize),
    /// envoyer, ou arrêter la réponse
    Send,
    Attach,
    Unattach(usize),
    /// copier la réponse du groupe
    Copy(usize),
    /// raisonnement replié ou déplié
    Think(String),
    /// fichier trouvé
    OpenPath(String),
    /// lien d'une réponse
    Url(String),
    /// proposition de modification de note : appliquer ou refuser
    NoteEdit(String, bool),
    /// carte « clé manquante » : page Aeria des réglages
    ChatSettings,
    Set(&'static str, &'static str),
    Adv(u8),
    FreeModel(String),
    Conn(aeria::Conn),
    Md(String, modes_page::Md),
    ModeAdd,
    PillOpen,
    PillStop,
    MenuPick(usize),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Cursor {
    Arrow,
    Hand,
    Text,
}

struct Hit {
    act: Act,
    rect: Rect,
    cursor: Cursor,
}

/// Demandes de l'interface à la fenêtre.
/// Ordres au micro (`crate::voice::Voice`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum VoiceDo {
    Listen,
    Cancel,
    Status,
    Download(&'static str),
    Delete(&'static str),
}

#[derive(PartialEq, Debug)]
pub enum Cmd {
    Voice(VoiceDo),
    /// annuler, refaire ou arrêter ce qui s'écrit dans l'appli active
    Write(crate::write::Do),
    /// chercher une nouvelle version sur GitHub
    UpdateCheck,
    /// télécharger et installer cette version
    Update(String),
    Chime,
    /// son du toc toc
    Knock,
    Open,
    Bar,
    Hide,
    Pin(bool),
    /// le contenu du mini-dock a changé
    Mini,
    /// largeur ou hauteur changée dans les réglages
    Resize,
    /// montrer la carte du morceau
    Reveal,
    /// ordre pour l'appli qui joue
    Media(Do),
    /// chercher les paroles d'un morceau, ou abandonner la recherche en cours
    Lyrics(Track),
    NoLyrics,
    /// suivre ou non les notifications des autres applis
    Notifs(bool),
    /// ouvrir l'appli d'une notification, ou une page web
    OpenApp(String),
    Link(&'static str),
    /// requête à un service de conversation
    Http(Ask),
    Claude(ClaudeJob),
    /// arrêter la réponse en cours
    Cancel(u64),
    ClaudeCheck,
    ClaudeLogin,
    Search { id: u64, words: String, ext: String, from: String, to: String },
    /// capture d'écran, aussi dans un fichier pour Claude Code
    Shot { id: u64, file: bool },
    /// page ou fichier demandé par Aeria
    Url(String),
    File(String),
    /// mettre ce texte dans le presse-papiers
    Copy(String),
    /// pareil pour un code : hors des historiques, effacé au bout de 2 minutes
    Secret(String),
    /// message éphémère pour le téléphone (`phone_notes.rs`)
    Phone(serde_json::Value),
    /// étapes de démarrage d'un mode : type, valeur
    Steps(Vec<(String, String)>),
    /// fenêtre « Parcourir… » d'un mode
    Pick,
    /// choisir des fichiers à joindre
    Attach,
    /// choisir sa photo de profil
    Photo,
    /// emporter ces fichiers de l'étagère avec la souris
    DragOut(Vec<String>),
    /// créer un compte de synchro (`new`) ou s'y connecter
    SyncJoin { email: String, password: String, new: bool },
    /// lien de jumelage d'un nouvel appareil
    SyncPair,
    /// changer le mot de passe du compte
    SyncPassword { old: String, new: String },
    /// liste des appareils du compte, après avoir retiré celui-ci s'il est donné
    SyncDevices(Option<String>),
    SyncStop,
    /// fichiers échangés avec un ami
    Pass(crate::pass::Do),
    /// fichiers à laisser sur le relais : le téléphone n'est pas là pour les prendre en direct
    Store(Vec<std::path::PathBuf>),
    /// demande au relais sur le profil ou les amis
    Social { method: &'static str, path: String, body: serde_json::Value, want: crate::relay::Want },
    Quit,
}

/// Demande à Claude Code.
#[derive(PartialEq, Debug)]
pub struct ClaudeJob {
    pub id: u64,
    pub model: &'static str,
    pub effort: &'static str,
    /// conversation à reprendre, ou rien
    pub session: String,
    pub web: bool,
    pub screen: bool,
    pub system: String,
    pub prompt: String,
}

#[derive(Clone, Copy)]
pub enum Key {
    Left,
    Right,
    Home,
    End,
    Back,
    Delete,
    Enter,
    Escape,
    Up,
    Down,
    Tab,
    All,
    Copy,
    Cut,
    Paste,
    Digit(usize),
    WordLeft,
    WordRight,
    WordBack,
    WordDelete,
    Top,
    Bottom,
    Style(u8),
    Undo,
    Redo,
}

struct Tr {
    from: f32,
    to: f32,
    start: f64,
    dur: f32,
    ease: Ease,
}

pub struct Theme {
    pub fg: Color,
    pub fg2: Color,
    pub fg3: Color,
    pub glass_a: Color,
    pub glass_b: Color,
    pub stroke: Color,
    pub stroke_hi: Color,
    pub hover: Color,
    pub press: Color,
    pub field: Color,
    pub shadow: Color,
    pub fill: Color,
    pub blob: f32,
    pub accent: Color,
    pub accent2: Color,
    /// couleur de la pochette, ou l'accent sans musique
    pub tint: Color,
    pub dark: bool,
}

impl Theme {
    pub(crate) fn new(s: &crate::model::Settings) -> Theme {
        let c = Color::rgba;
        let w = |a| c(255, 255, 255, a);
        let k = |a| c(16, 16, 28, a);
        let (accent, accent2, dark) = (s.accent, s.accent2, s.dark);
        if dark {
            Theme {
                fg: w(0.94),
                fg2: w(0.62),
                fg3: w(0.40),
                glass_a: w(0.085),
                glass_b: w(0.028),
                stroke: w(0.11),
                stroke_hi: w(0.24),
                hover: w(0.08),
                press: w(0.14),
                field: c(0, 0, 0, 0.22),
                shadow: c(0, 0, 0, 0.5),
                fill: c(22, 22, 32, 0.985),
                blob: 0.30,
                accent,
                accent2,
                tint: accent,
                dark,
            }
        } else {
            Theme {
                fg: k(0.92),
                fg2: k(0.60),
                fg3: k(0.40),
                glass_a: w(0.62),
                glass_b: w(0.30),
                stroke: w(0.75),
                stroke_hi: w(0.98),
                hover: c(0, 0, 0, 0.05),
                press: c(0, 0, 0, 0.09),
                field: w(0.55),
                shadow: c(50, 50, 90, 0.22),
                fill: c(246, 247, 252, 1.0),
                blob: 0.22,
                accent,
                accent2,
                tint: accent,
                dark,
            }
        }
    }

    /// Accent pour un texte ou une icône posés sur le verre : éclairci (thème sombre) ou foncé (thème clair) juste
    /// assez pour rester lisible, même survolé. `accent` seul est fait pour les fonds, sous du texte blanc ; celui
    /// d'une pochette est presque invisible en texte.
    pub(crate) fn ink(&self) -> Color {
        let back = self.hover.over(self.glass_a.over(Color { a: 1.0, ..self.fill }));
        let end = if self.dark { Color::WHITE } else { Color::rgba(16, 16, 28, 1.0) };
        (0..20).map(|i| self.accent.mix(1.0 - i as f32 * 0.05, end)).find(|c| c.contrast(back) >= 4.5).unwrap_or(end)
    }
}

pub const ASK: usize = 0;
const ADD: usize = 1;
const NEW: usize = 2;
const REM: usize = 3;
const DUR: usize = 4;
/// titre de la note ouverte
const TITLE: usize = 5;
/// tâche en cours de modification
const EDIT: usize = 6;
/// Le champ date et heure et le texte d'une note prennent aussi le clavier, mais ne sont pas des `Field`.
/// saisie de la conversation, clés, instructions
pub(super) const MSG: usize = 7;
pub(super) const KEY: usize = 8;
pub(super) const FREE: usize = 9;
pub(super) const INSTR: usize = 10;
/// champ partagé des modes (nom, appli, valeur d'une étape)
pub(super) const MODE: usize = 11;
/// nom du dossier de notes ouvert
const FOLDER: usize = 12;
/// adresse e-mail et mot de passe du compte de synchro
const SYNC: usize = 13;
const SYNC_PW: usize = 14;
/// pseudo choisi, et celui d'un ami à ajouter
const PSEUDO: usize = 15;
const FRIEND: usize = 16;
/// nouveau mot de passe du compte
const SYNC_NEW: usize = 17;
const WHEN: usize = 100;
const NOTE: usize = 101;

/// Menu ouvert par-dessus l'écran Rappels.
#[derive(Clone, Copy, PartialEq)]
enum Popup {
    /// année et mois affichés
    Calendar(i32, u32),
    Repeat,
    /// liste de choix (`Ui::menu`)
    Menu,
}

/// Ce qui arrive à une ligne une fois son animation finie.
#[derive(Clone, Copy, PartialEq)]
enum Out {
    /// tâche cochée : la coche se dessine, puis la tâche change de section
    Check,
    Delete,
    RemDone,
    RemDelete,
    RemSnooze,
    RemClear,
    Note,
    Folder,
    Shelf,
}

/// Saisie d'un rappel.
#[derive(Default)]
struct Draft {
    when: Moment,
    /// échéance retenue (plus précise que le champ : « dans 30 secondes »)
    due: Option<i64>,
    /// heure choisie à la main : le texte ne la change plus
    manual: bool,
    chip: Option<usize>,
    repeat: usize,
    /// rappel en cours de modification : id et texte d'origine
    editing: Option<(String, String)>,
}

pub struct Ui {
    pub m: Model,
    pub t: Theme,
    pub state: State,
    pub pinned: bool,
    pub tab: Tab,
    pub cmds: Vec<Cmd>,
    pub chat: Chat,
    /// état de la synchro (page Compte)
    pub sync: devices::SyncView,
    friends: friends::Friends,
    /// prochaine image voulue (ms, même horloge que `now`), infini = rien ne bouge
    pub next: f64,
    /// prochaine image de l'orbe seul, qui tourne sans cesse : inutile de tout redessiner pour lui
    pub orb_next: f64,
    /// taille du mini-dock (DIP) ; largeur 0 = rien à montrer
    pub mini_w: f32,
    mini_h: f32,
    music: music::Music,
    pill: mini::Pill,
    notice: Option<mini::Notice>,
    offers: offer::Offers,
    low: low::Low,
    phone_notes: phone_notes::PhoneNotes,
    direct: direct::Direct,
    /// personne devant le PC depuis un moment (`Dock`)
    pub away: bool,
    write: Option<write::Write>,
    /// réponse de Windows à la demande d'accès aux notifications
    notifs: Option<Status>,
    now: f64,
    wall: i64,
    trs: HashMap<u64, Tr>,
    marks: HashMap<u64, f64>,
    hits: Vec<Hit>,
    hit_clip: Option<Rect>,
    hovered: Vec<Act>,
    pressed: Option<Act>,
    mouse: (f32, f32),
    fields: [Field; 18],
    draft: Draft,
    popup: Option<Popup>,
    /// champ sous lequel le menu s'ouvre
    anchor: Rect,
    focus: Option<usize>,
    selecting: bool,
    scroll: f32,
    scroll_max: f32,
    entered: f64,
    strip_at: f64,
    toast: Option<(String, f64)>,
    /// lignes qui quittent leur liste : id, début, suite
    leaving: Vec<(String, f64, Out)>,
    /// tâche modifiée sur place
    editing: Option<String>,
    note: Option<notes::Open>,
    /// dossier de notes ouvert
    folder: Option<String>,
    /// carte de note tenue à la souris
    grab: Option<notes::Grab>,
    /// cartes de la grille des notes, avec la révision dont elles viennent
    cards: Option<(u64, Rc<Vec<notes::Card>>)>,
    /// page des réglages
    page: usize,
    /// curseur de réglage tenu à la souris : réglage, rail (fenêtre), valeur
    slide: Option<(&'static str, Rect, f32)>,
    autostart: bool,
    /// réponses mises en page
    md_cache: HashMap<u64, Rc<Vec<chat::Para>>>,
    /// raisonnements dépliés
    thoughts: std::collections::HashSet<String>,
    /// groupes de messages déjà montrés : les suivants arrivent avec une animation
    chat_seen: usize,
    /// la conversation suit le bas
    stick: bool,
    /// carte Connexion des réglages, hauteur de l'image précédente
    aeria_h: f32,
    /// des fichiers survolent le dock
    pub dropping: bool,
    shelf: shelf::Shelf,
    pub voice: listen::VoiceView,
    pub vpill: listen::Pill,
    pub update: update::UpdateView,
    pub phone: phone::PhoneIntro,
    /// page Modes : hauteur de la carte, mode ouvert (aucun = la liste), ligne dépliée
    modes_h: f32,
    mode_open: Option<String>,
    mode_row: Option<modes_page::Md>,
    /// curseurs de volume des actions : zone, mode, action
    vol_rails: Vec<(Rect, String, usize)>,
    slide_step: Option<(String, usize)>,
    /// champ de mode en cours d'édition
    mode_edit: Option<(String, modes_page::Md)>,
    /// menu ouvert : choix, et l'élément qui l'a ouvert
    menu: Vec<(String, Act)>,
    menu_for: Option<Act>,
    /// « Parcourir… » en attente : mode, action (aucune = appli à surveiller)
    picking: Option<(String, Option<usize>)>,
    /// rubriques « Avancé » ouvertes
    adv: std::collections::HashSet<u8>,
}

/// `filter: brightness(k)`
fn bright(c: Color, k: f32) -> Color {
    Color { r: (c.r * k).min(1.0), g: (c.g * k).min(1.0), b: (c.b * k).min(1.0), a: c.a }
}

fn key(name: &str, n: impl std::hash::Hash) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    (name, n).hash(&mut h);
    h.finish()
}

impl Ui {
    pub fn new(m: Model) -> Ui {
        Ui {
            page: settings::first_page(m.setting("settingsPage")),
            chat: Chat::load(&m),
            music: music::Music::new(&Theme::new(&m.settings)),
            t: Theme::new(&m.settings),
            low: low::Low::new(&m),
            phone_notes: Default::default(),
            direct: Default::default(),
            away: false,
            m,
            state: State::Hidden,
            pinned: false,
            tab: Tab::Today,
            cmds: Vec::new(),
            sync: devices::SyncView::default(),
            friends: friends::Friends::default(),
            next: f64::INFINITY,
            orb_next: f64::INFINITY,
            mini_w: 0.0,
            mini_h: MINI_H,
            pill: mini::Pill::default(),
            notice: None,
            offers: offer::Offers::default(),
            write: None,
            notifs: None,
            now: 0.0,
            wall: crate::clock::now_ms(),
            trs: HashMap::new(),
            marks: HashMap::new(),
            hits: Vec::new(),
            hit_clip: None,
            hovered: Vec::new(),
            pressed: None,
            mouse: (-1.0, -1.0),
            fields: [
                Field::new("Demander à Aeria…"),
                Field::new("Ajouter une tâche…"),
                Field::new("Ajouter une tâche…  (Entrée)"),
                Field::new("Me rappeler de…  ex. « appeler Paul demain à 14h »"),
                Field::new("Autre durée : 7, 1:30, 1h20…"),
                Field::new("Titre de la note"),
                Field::new(""),
                Field::area("Écris à Aeria…"),
                Field::secret("sk-ant-…"),
                Field::secret("Colle ta clé gratuite…"),
                Field::area("Ex. : tutoie-moi, je suis développeur, réponds très brièvement…"),
                Field::new(""),
                Field::new("Nom du dossier"),
                Field::new("Adresse e-mail"),
                Field::secret("Mot de passe"),
                Field::new("Ton pseudo"),
                Field::new("Pseudo ou code d'un ami"),
                Field::secret("Nouveau mot de passe"),
            ],
            md_cache: HashMap::new(),
            thoughts: std::collections::HashSet::new(),
            chat_seen: usize::MAX,
            stick: true,
            aeria_h: 400.0,
            dropping: false,
            shelf: shelf::Shelf::default(),
            voice: listen::VoiceView::default(),
            vpill: listen::Pill::default(),
            update: update::UpdateView::default(),
            phone: phone::PhoneIntro::default(),
            modes_h: 200.0,
            mode_open: None,
            mode_row: None,
            vol_rails: Vec::new(),
            slide_step: None,
            mode_edit: None,
            menu: Vec::new(),
            menu_for: None,
            picking: None,
            adv: std::collections::HashSet::new(),
            draft: Draft::default(),
            popup: None,
            anchor: Rect::default(),
            focus: None,
            selecting: false,
            scroll: 0.0,
            scroll_max: 0.0,
            entered: -1e9,
            strip_at: 0.0,
            toast: None,
            leaving: Vec::new(),
            editing: None,
            note: None,
            folder: None,
            grab: None,
            cards: None,
            slide: None,
            autostart: crate::platform::autostart(),
        }
    }

    pub fn full_w(&self) -> f32 {
        self.m.settings.width + 2.0 * PAD
    }

    // -------------------------------------------------------------- animations

    fn dur(&self, ms: f32) -> f32 {
        if self.m.settings.reduce { 0.0 } else { ms }
    }

    fn soon(&mut self, ms: f64) {
        self.next = self.next.min(self.now + ms);
    }

    /// Transition CSS : renvoie la valeur courante de `k`, qui rejoint `to` quand il change.
    fn tr(&mut self, k: u64, to: f32, ms: f32, ease: Ease) -> f32 {
        let (now, dur) = (self.now, self.dur(ms));
        let t = self.trs.entry(k).or_insert(Tr { from: to, to, start: 0.0, dur: 0.0, ease });
        let value = |t: &Tr| {
            let p = if t.dur <= 0.0 { 1.0 } else { ((now - t.start) / t.dur as f64).min(1.0) as f32 };
            (lerp(t.from, t.to, t.ease.at(p)), p >= 1.0)
        };
        if t.to != to {
            let from = value(t).0;
            *t = Tr { from, to, start: now, dur, ease };
        }
        let (v, done) = value(t);
        if !done {
            self.soon(16.0);
        }
        v
    }

    fn on(&mut self, k: u64, on: bool, ms: f32, ease: Ease) -> f32 {
        self.tr(k, if on { 1.0 } else { 0.0 }, ms, ease)
    }

    /// Avancement (0..1) d'une animation démarrée à `start`.
    fn anim(&mut self, start: f64, delay: f64, ms: f32) -> f32 {
        let d = self.dur(ms) as f64;
        let p = if d <= 0.0 { 1.0 } else { ((self.now - start - delay) / d).clamp(0.0, 1.0) as f32 };
        if p < 1.0 {
            self.soon(16.0);
        }
        p
    }

    fn mark(&self, k: u64) -> f64 {
        self.marks.get(&k).copied().unwrap_or(-1e9)
    }

    fn phase(&self, ms: f64) -> f32 {
        if self.m.settings.reduce { 0.0 } else { (self.now / ms).fract() as f32 }
    }

    /// Phase (0..1) d'une animation sans fin de période `ms`. Une image toutes les 33 ms suffit ; les halos du
    /// fond, très lents et très flous, avancent avec l'horloge, qui redessine déjà tout chaque seconde (une image
    /// complète du panneau coûte 15 à 40 ms : trois par seconde de plus pesaient autant que tout le reste).
    fn cycle(&mut self, ms: f64) -> f32 {
        if !self.m.settings.reduce {
            self.soon(if ms >= 40_000.0 { 1000.0 } else { 33.0 });
        }
        self.phase(ms)
    }

    /// Aller-retour `ease-in-out` (`alternate`), `ms` par trajet.
    fn swing(&mut self, ms: f64) -> f32 {
        let p = self.cycle(ms * 2.0) * 2.0;
        Ease::InOut.at(if p > 1.0 { 2.0 - p } else { p })
    }

    /// Début d'un groupe transformé et estompé ; `fx_end` le ferme.
    fn fx(&mut self, cv: &mut Canvas, r: &Rect, opacity: f32, scale: f32, dx: f32, dy: f32) -> bool {
        cv.save();
        cv.translate(dx, dy);
        if scale != 1.0 {
            cv.scale_at(scale, scale, r.cx(), r.cy());
        }
        let group = opacity < 0.995;
        if group {
            cv.group(&r.inset(-34.0), opacity.max(0.0));
        }
        group
    }

    fn fx_end(&mut self, cv: &mut Canvas, group: bool) {
        if group {
            cv.pop();
        }
        cv.restore();
    }

    // -------------------------------------------------------------- survol et clic

    fn hit(&mut self, cv: &Canvas, act: Act, r: &Rect, cursor: Cursor) {
        let mut rect = cv.to_view(r);
        if let Some(c) = &self.hit_clip {
            rect = rect.intersect(c);
        }
        self.hits.push(Hit { act, rect, cursor });
    }
    fn button(&mut self, cv: &Canvas, act: Act, r: &Rect) {
        self.hit(cv, act, r, Cursor::Hand);
    }
    fn is_hover(&self, act: &Act) -> bool {
        self.hovered.contains(act)
    }
    /// 0..1 : survolé, avec la transition des boutons (.2s).
    fn hover(&mut self, act: &Act) -> f32 {
        let on = self.is_hover(act);
        self.on(key("hover", act), on, 200.0, Ease::Css)
    }
    /// Échelle d'un bouton enfoncé (`button:active`).
    fn press(&mut self, act: &Act) -> f32 {
        let down = self.pressed.as_ref() == Some(act) && self.is_hover(act);
        self.tr(key("press", act), if down { 0.92 } else { 1.0 }, 400.0, Ease::Spring)
    }

    fn update_hover(&mut self) {
        let (x, y) = self.mouse;
        // Derrière un menu ou une note ouverte, rien ne réagit.
        let from = self.hits.iter().rposition(|h| matches!(h.act, Act::Shield | Act::NoteBg)).unwrap_or(0);
        self.hovered = self.hits[from..].iter().filter(|h| h.rect.contains(x, y)).map(|h| h.act.clone()).collect();
    }
    fn top_hit(&self) -> Option<&Hit> {
        self.hits.iter().rev().find(|h| h.rect.contains(self.mouse.0, self.mouse.1))
    }
    pub fn cursor(&self) -> Cursor {
        self.top_hit().map_or(Cursor::Arrow, |h| h.cursor)
    }
    /// Le clic droit déplace le dock partout sauf dans un champ.
    pub fn can_drag(&self) -> bool {
        !matches!(self.top_hit(), Some(Hit { act: Act::Focus(_) | Act::When(_) | Act::Body | Act::Slider(_), .. }))
    }

    pub fn mouse_move(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
        self.update_hover();
        if self.grab.is_some() {
            self.note_grab_move();
        }
        self.shelf_pull();
        if self.selecting {
            match self.focus {
                _ if self.slide.is_some() => self.slide_to(x),
                Some(NOTE) => self.note_drag(x, y),
                Some(f) => self.fields[f].drag_to((x, y)),
                None => {}
            }
        }
        self.next = self.now;
    }
    pub fn mouse_leave(&mut self) {
        if !self.selecting {
            self.mouse_move(-1.0, -1.0);
        }
    }
    pub fn mouse_down(&mut self, double: bool) {
        let hit = self.top_hit().map(|h| (h.act.clone(), h.rect));
        self.pressed = hit.as_ref().map(|h| h.0.clone());
        match hit {
            Some((Act::Focus(f), _)) => {
                self.set_focus(Some(f));
                self.fields[f].click(self.mouse);
                if double {
                    self.fields[f].select_all();
                }
                self.selecting = !double;
            }
            Some((Act::When(i), _)) => {
                self.set_focus(Some(WHEN));
                self.draft.when.go(i);
            }
            Some((Act::Body, _)) => self.note_down(double),
            Some((Act::Slider(k), rail)) => {
                self.set_focus(None);
                if k == "stepvol" {
                    self.slide_step = self.vol_rails.iter().find(|v| v.0 == rail).map(|v| (v.1.clone(), v.2));
                }
                self.slide = Some((k, rail, 0.0));
                self.selecting = true;
                self.slide_to(self.mouse.0);
            }
            Some((Act::ShelfItem(_) | Act::ShelfAll, _)) => {
                self.set_focus(None);
                self.shelf_down();
            }
            Some((Act::TodoText(id), _)) if double => self.edit_todo(id),
            Some((Act::NoteOpen(id), card)) if !double && self.note.is_none() => {
                self.set_focus(None);
                self.note_grab(id, card);
            }
            // Les outils agissent sur la sélection : ils ne la font pas perdre.
            Some((Act::Tool(_) | Act::NoteThemes | Act::NoteTheme(_) | Act::NoteFolders | Act::NoteFolder(_), _)) => {}
            _ => self.set_focus(None),
        }
    }
    pub fn mouse_up(&mut self) {
        self.shelf_up();
        self.selecting = false;
        self.slide_end();
        if self.note_drop() {
            self.pressed = None;
            self.next = self.now;
            return;
        }
        let (down, up) = (self.pressed.take(), self.top_hit().map(|h| h.act.clone()));
        if let (Some(a), true) = (down.clone(), down == up) {
            self.click(a);
        }
        self.next = self.now;
    }
    /// `dy` en crans, positif vers le haut.
    pub fn wheel(&mut self, dy: f32) {
        self.next = self.now;
        match self.popup {
            Some(Popup::Calendar(..)) => return self.month(if dy > 0.0 { -1 } else { 1 }),
            Some(_) => return,
            None => {}
        }
        if self.update_wheel(dy) {
            return;
        }
        if self.tab == Tab::Notes && self.note_wheel(dy) {
            return;
        }
        if self.tab == Tab::Music {
            return self.music_wheel(dy);
        }
        if self.tab == Tab::Settings && self.focus == Some(INSTR) && self.is_hover(&Act::Focus(INSTR)) {
            return self.fields[INSTR].roll(dy * 40.0);
        }
        if self.tab == Tab::Chat && self.is_hover(&Act::Focus(MSG)) && self.fields[MSG].text().contains('\n') {
            return self.fields[MSG].roll(dy * 40.0);
        }
        self.scroll = (self.scroll - dy * 100.0).clamp(0.0, self.scroll_max);
        if self.tab == Tab::Chat {
            self.stick = self.scroll >= self.scroll_max - 60.0;
        }
        self.next = self.now;
    }

    fn set_focus(&mut self, f: Option<usize>) {
        let old = self.focus;
        self.focus = f;
        if let (Some(old), true) = (old, f != old) {
            match old {
                EDIT => self.end_edit(true),
                TITLE | NOTE => self.save_note(),
                FOLDER => self.folder_typed(),
                INSTR => self.save_instructions(),
                MODE => {
                    self.commit_mode_field();
                    self.mode_edit = None;
                }
                _ => {}
            }
            if let Some(old) = self.fields.get_mut(old) {
                old.collapse();
            }
        }
        if let Some(f) = f.and_then(|f| self.fields.get_mut(f)) {
            f.blink = self.now;
        }
        self.next = self.now;
    }

    pub fn char(&mut self, c: u16) {
        let (Some(f), true) = (self.focus, c >= 32 && c != 127) else { return };
        self.next = self.now;
        if f == WHEN {
            self.draft.when.char(char::from_u32(c as u32).unwrap_or(' '));
            return self.when_typed();
        }
        if f == NOTE {
            return self.note_char(c);
        }
        self.fields[f].insert(&[c]);
        self.fields[f].blink = self.now;
        match f {
            REM => self.reminder_typed(),
            TITLE => self.title_typed(),
            FOLDER => self.folder_typed(),
            _ => {}
        }
    }

    pub fn key(&mut self, k: Key, shift: bool) {
        self.next = self.now;
        if self.popup_key(k) {
            return;
        }
        match (k, self.focus) {
            (Key::Escape, Some(EDIT)) => {
                self.end_edit(false);
                self.focus = None;
            }
            (Key::Escape, _) if self.note_escape() => {}
            (Key::Escape, _) if self.tab == Tab::Reminders && self.draft.editing.is_some() => self.cancel_reminder_edit(),
            (Key::Escape, _) => self.cmds.push(Cmd::Hide),
            (Key::Digit(n), _) if (1..=7).contains(&n) => self.open_tab(TABS[n - 1]),
            (k, Some(NOTE)) => self.note_key(k, shift),
            (Key::Enter | Key::Tab, Some(TITLE)) => self.set_focus(Some(NOTE)),
            (Key::Enter | Key::Tab, Some(SYNC)) => self.set_focus(Some(SYNC_PW)),
            (Key::Enter, Some(EDIT | FOLDER)) => self.set_focus(None),
            (Key::Enter, Some(MSG)) if !shift => self.send_message(),
            (Key::Enter, Some(f)) if f != MSG && f != INSTR => self.submit(f),
            (Key::Tab, Some(REM)) => {
                self.set_focus(Some(WHEN));
                self.draft.when.go(if shift { 4 } else { 0 });
            }
            (k, Some(WHEN)) => self.when_key(k, shift),
            (k, Some(f)) => {
                let before = matches!(f, REM | TITLE | FOLDER).then(|| self.fields[f].text());
                self.fields[f].key(k, shift);
                self.fields[f].blink = self.now;
                if before.is_some_and(|t| t != self.fields[f].text()) {
                    match f {
                        REM => self.reminder_typed(),
                        TITLE => self.title_typed(),
                        _ => self.folder_typed(),
                    }
                }
            }
            _ => {}
        }
    }

    // -------------------------------------------------------------- actions

    fn say(&mut self, text: &str) {
        self.toast = Some((text.into(), self.now));
    }

    pub fn open_tab(&mut self, tab: Tab) {
        if tab != self.tab {
            self.tab = tab;
            self.scroll = 0.0;
            self.popup = None;
            self.marks.insert(key("stretch", 0), self.now);
            self.set_focus(None);
        }
        if tab == Tab::Chat {
            self.stick = true;
        }
        if self.state != State::Panel {
            self.cmds.push(Cmd::Open);
        }
    }

    /// Onglet qui attend l'utilisateur : rappels qui ont sonné d'abord, puis minuteur terminé.
    fn alert_tab(&self) -> Option<Tab> {
        if !self.m.pending().is_empty() {
            Some(Tab::Reminders)
        } else {
            (self.m.timer.state() == TimerState::Ringing).then_some(Tab::Timer)
        }
    }

    /// Rappel fait ou reporté de 10 minutes ; minuteur arrêté ou relancé pour une minute.
    fn answer_alert(&mut self, id: &str, done: bool) {
        match (done, id == "timer") {
            (true, true) => self.m.timer_reset(),
            (true, false) => self.m.complete(id),
            (false, true) => self.m.timer_minute(),
            (false, false) => self.m.snooze(id, 10),
        }
    }

    fn submit(&mut self, f: usize) {
        if f == ASK {
            self.ask_bar();
        } else if f == MODE {
            self.submit_mode_field();
        } else if f == KEY || f == FREE {
            self.save_key(f);
        } else if f == SYNC_PW && self.m.sync_on() {
            self.set_focus(Some(SYNC_NEW));
        } else if f == SYNC_NEW {
            self.sync_do(devices::SyncDo::SetPassword);
        } else if f == SYNC_PW {
            self.sync_do(devices::SyncDo::Login);
        } else if f == PSEUDO {
            self.friend_do(friends::FriendDo::Name);
        } else if f == FRIEND {
            self.friend_do(friends::FriendDo::Ask);
        } else if f == REM || f == WHEN {
            self.submit_reminder();
        } else if f == DUR {
            self.submit_duration();
        } else if let Some(id) = self.m.add_todo(&self.fields[f].text()) {
            self.fields[f].clear();
            self.marks.insert(key("pop", &id), self.now);
        }
    }

    /// Ouvre une page des réglages par son nom, pour les captures hors écran.
    #[cfg(feature = "shot")]
    pub fn page(id: &str) -> Act {
        Act::Page(settings::first_page(id))
    }
    /// Comme un clic, pour les captures hors écran.
    #[cfg(feature = "shot")]
    pub fn act(&mut self, a: Act) {
        self.click(a);
    }

    fn click(&mut self, a: Act) {
        match a {
            Act::Orb => {
                let tab = self.alert_tab().unwrap_or(Tab::Chat);
                self.open_tab(tab);
                if tab == Tab::Chat {
                    self.set_focus(Some(MSG));
                }
            }
            Act::Nav(t) if self.state == State::Panel && self.tab == t => self.cmds.push(Cmd::Bar),
            Act::Nav(t) | Act::Open(t) | Act::Card(t) => self.open_tab(t),
            Act::Back => self.open_tab(Tab::Today),
            Act::ShelfItem(_) | Act::ShelfDel(_) | Act::ShelfAll | Act::ShelfClear => self.shelf_click(a),
            Act::Pin => self.cmds.push(Cmd::Pin(!self.pinned)),
            Act::Pill => self.pill_click(),
            Act::Mic(f) => self.mic(f),
            Act::UpdCheck | Act::UpdReleases | Act::UpdInstall | Act::UpdLater | Act::UpdSkip | Act::WhatsNewClose | Act::FilmOpen | Act::FilmReplay | Act::FilmText => self.update_click(a),
            Act::PhoneOpen | Act::PhoneStep(_) | Act::PhoneClose | Act::PhonePair => self.phone_click(a),
            Act::VoiceDownload | Act::VoiceDelete | Act::PillClose => self.voice_click(a),
            Act::AlertDone | Act::AlertSnooze => {
                let Some(id) = self.m.alerts.last().map(|a| a.id.clone()) else { return };
                self.answer_alert(&id, a == Act::AlertDone);
            }
            Act::LowOk => self.low_ok(),
            Act::CodeCopy => self.code_copy(),
            Act::CodeClose => self.code_close(),
            Act::PillDone(id) => self.answer_pill(&id, true),
            Act::PillSnooze(id) => self.answer_pill(&id, false),
            Act::Offer(label) => self.accept_offer(label),
            Act::Write(label) => self.write_click(label),
            Act::RemDone(id) if self.tab == Tab::Reminders => self.leave(id, Out::RemDone),
            Act::RemSnooze(id) if self.tab == Tab::Reminders => self.leave(id, Out::RemSnooze),
            Act::RemDel(id) => self.leave(id, Out::RemDelete),
            Act::ClearRems => {
                for i in self.m.finished() {
                    self.leave(self.m.reminders[i].s("id").into(), Out::RemClear);
                }
            }
            Act::RemAdd => self.submit_reminder(),
            Act::RemEdit(id) => self.edit_reminder(&id),
            Act::RemCancel => self.cancel_reminder_edit(),
            Act::Chip(i) => self.chip_time(i),
            Act::Calendar => self.open_calendar(),
            Act::Month(d) => self.month(d),
            Act::Day(d) => self.pick_day(d),
            Act::Repeat => self.open_popup(Popup::Repeat),
            Act::Choose(i) => (self.draft.repeat, self.popup) = (i, None),
            Act::Shield => self.popup = None,
            Act::RemDone(id) => self.m.complete(&id),
            Act::RemSnooze(id) => {
                self.m.snooze(&id, 10);
                self.say("Reporté de 10 minutes");
            }
            Act::TodoDone(id) => {
                if self.m.todos.iter().any(|t| t.s("id") == id && t.b("done")) {
                    self.m.set_done(&id, false);
                } else {
                    self.leave(id, Out::Check);
                }
            }
            Act::TodoStar(id) => {
                self.m.toggle_star(&id);
                self.marks.insert(key("pop", &id), self.now);
            }
            Act::TodoDel(id) => self.leave(id, Out::Delete),
            Act::ClearDone => self.m.clear_done(),
            Act::TimerToggle => self.m.timer_toggle(),
            Act::TimerReset | Act::TimerOk => self.m.timer_reset(),
            Act::TimerPlus => self.m.timer_minute(),
            Act::TimerMode(down) => {
                if !self.m.timer_mode(down) {
                    self.say("Réinitialise le minuteur pour changer de mode");
                }
            }
            Act::Preset(min) => self.m.timer_countdown(min * 60_000),
            Act::TimerGo => self.submit_duration(),
            Act::PillOption => self.m.set("timerPill", !self.m.settings.timer_pill),
            Act::NoteNew => self.new_note(),
            Act::NoteOpen(id) => self.open_note(&id),
            Act::NoteDel(id) => self.leave(id, Out::Note),
            Act::NoteBack => self.close_note(),
            Act::NoteTrash => self.trash_note(),
            Act::NoteThemes => self.note_themes(),
            Act::NoteTheme(i) => self.note_theme(i),
            Act::NoteFolders => self.note_folders(),
            Act::NoteFolder(f) => self.note_folder(&f),
            Act::FolderNew => self.new_folder(),
            Act::FolderOpen(id) => self.open_folder(&id),
            Act::FolderDel(id) => self.leave(id, Out::Folder),
            Act::FolderBack => self.close_folder(),
            Act::Tool(t) => self.note_tool(t),
            Act::MusicToggle => self.music_do(Do::Toggle),
            Act::MusicNext => self.music_do(Do::Next),
            Act::MusicPrev => self.music_do(Do::Prev),
            Act::LyricsOpen => self.toggle_lyrics(),
            Act::Line(i) => self.to_line(i),
            Act::Link(url) => self.cmds.push(Cmd::Link(url)),
            Act::Md(..) | Act::ModeAdd | Act::PillOpen | Act::PillStop | Act::MenuPick(_) => self.mode_click(a),
            Act::Set(..) | Act::Adv(_) | Act::FreeModel(_) | Act::Conn(_) => self.aeria_click(a),
            Act::Page(_) | Act::Dark(_) | Act::Accent(_) | Act::Mode(_) | Act::Switch(_) | Act::Source(_) => {
                self.change_setting(a)
            }
            Act::Sync(d) => self.sync_do(d),
            Act::Friend(d) => self.friend_do(d),
            Act::Quit => self.cmds.push(Cmd::Quit),
            Act::Focus(_) | Act::Row(_) | Act::When(_) | Act::TodoText(_) | Act::Body | Act::NoteBg => {}
            Act::Slider(_) | Act::Lyrics => {}
            Act::Attach => self.cmds.push(Cmd::Attach),
            Act::NewChat
            | Act::Suggest(_)
            | Act::Send
            | Act::Unattach(_)
            | Act::Copy(_)
            | Act::Think(_)
            | Act::OpenPath(_)
            | Act::Url(_)
            | Act::NoteEdit(..)
            | Act::ChatSettings => self.chat_click(a),
        }
        self.cmds.push(Cmd::Mini);
    }

    /// Fait partir une ligne ; `settle` applique la suite quand l'animation est finie.
    fn leave(&mut self, id: String, out: Out) {
        if !self.leaving.iter().any(|l| l.0 == id) {
            self.leaving.push((id, self.now, out));
        }
    }

    /// Applique le départ des lignes dont l'animation est finie (ou toutes, si le dock se range).
    fn settle(&mut self, all: bool) {
        if self.leaving.is_empty() {
            return;
        }
        let (now, all) = (self.now, all || self.m.settings.reduce);
        let (gone, stay): (Vec<_>, Vec<_>) =
            self.leaving.drain(..).partition(|l| all || now - l.1 >= if l.2 == Out::Check { 380.0 } else { 340.0 });
        self.leaving = stay;
        for (id, _, out) in &gone {
            match out {
                Out::Check => self.m.set_done(id, true),
                Out::Delete => self.m.delete_todo(id),
                Out::RemDone => self.m.complete(id),
                Out::RemDelete => self.m.delete_reminder(id),
                Out::RemSnooze => self.m.snooze(id, 10),
                Out::Note => self.m.delete_note(id),
                Out::Shelf => self.m.shelf_remove(std::slice::from_ref(id)),
                Out::Folder => {
                    self.m.delete_folder(id);
                    if self.folder.as_ref() == Some(id) {
                        self.folder = None;
                    }
                }
                Out::RemClear => {}
            }
            if matches!(out, Out::Check | Out::RemDone | Out::RemSnooze) {
                self.marks.insert(key("pop", id), now);
            }
        }
        if gone.iter().any(|g| g.2 == Out::RemClear) {
            self.m.clear_finished();
        }
        if !gone.is_empty() {
            self.cmds.push(Cmd::Mini);
        }
        if !self.leaving.is_empty() {
            self.soon(16.0);
        }
    }

    // -------------------------------------------------------------- vie du dock

    pub fn set_state(&mut self, s: State, now: f64) {
        self.now = now;
        let prev = self.state;
        self.state = s;
        if s == State::Progress {
            self.strip_at = now;
        }
        if s.open() && !prev.open() {
            self.entered = now;
            self.drop_notice(); // l'information est visible dans le dock
            self.drop_offer();
        }
        if s == State::Music && prev != s {
            self.marks.insert(key("mcard-in", 0), now);
        }
        if s == State::Listen && prev != s {
            self.marks.insert(key("listen-in", 0), now);
        }
        if prev == State::Listen && s != prev {
            self.pill_left();
        }
        if !s.open() {
            self.settle(true);
            self.shelf_up();
            self.set_focus(None);
            self.popup = None;
            self.pressed = None;
            self.selecting = false;
            self.slide = None;
        }
        self.next = now;
    }

    /// Enregistre tout ce qui ne l'est pas encore, avant de quitter.
    pub fn flush(&mut self) {
        self.set_focus(None);
        self.settle(true);
    }

    /// Le dock est caché : plus rien n'a besoin de ses animations passées.
    pub fn rest(&mut self) {
        self.grab = None;
        self.trs = HashMap::new();
        self.marks = HashMap::new();
        self.hits = Vec::new();
        self.hovered = Vec::new();
        self.mouse = (-1.0, -1.0);
        self.next = f64::INFINITY;
        self.cards = None;
        self.pill = mini::Pill::default();
        self.music.rest();
        if let Some(n) = &mut self.note {
            n.rest();
        }
    }

    pub fn focus_ask(&mut self) {
        self.set_focus(Some(ASK));
    }

    /// Une fois par seconde. Renvoie vrai si un rappel ou le minuteur vient de sonner.
    pub fn tick(&mut self, now: f64) -> bool {
        self.now = now;
        self.wall = crate::clock::now_ms();
        let rang = self.m.check(self.wall);
        if rang {
            self.marks.insert(key("alert", 0), now);
            self.ring_notice();
        }
        if self.state != State::Mini {
            self.run_notice();
            self.run_offer();
            self.run_write();
        }
        self.cmds.push(Cmd::Mini);
        self.low_tick();
        self.code_tick();
        self.orders(now);
        self.direct_tick(now);
        self.phone_tick(now);
        self.friends_tick();
        if self.state != State::Hidden {
            self.next = now;
        }
        rang
    }

    // -------------------------------------------------------------- dessin

    /// Dessine l'état courant ; `ox` = abscisse de la vue dans la fenêtre, `cut` = hauteur cachée au-dessus de l'écran.
    pub fn draw(&mut self, cv: &mut Canvas, ox: f32, cut: f32, now: f64) {
        self.now = now;
        self.next = f64::INFINITY;
        self.orb_next = f64::INFINITY;
        self.wall = crate::clock::now_ms();
        self.settle(false);
        self.run_notice();
        self.run_offer();
        self.run_code();
        self.run_write();
        self.dye();
        self.hits.clear();
        self.hit_clip = None;
        self.music.live = None;
        cv.save();
        cv.translate(ox, -cut);
        self.glass_shell(cv);
        self.peek(cv);
        self.strip(cv);
        self.pill(cv);
        self.music_card(cv);
        self.listen_pill(cv);
        self.panel(cv);
        self.bar(cv);
        self.update_overlays(cv);
        self.phone_overlay(cv);
        self.draw_popup(cv);
        self.draw_toast(cv);
        if self.drop_choices().len() > 1 {
            self.drop_zones(cv);
        } else {
            self.drop_hint(cv);
        }
        cv.restore();
        self.update_hover();
    }

    /// Zones de la vue qui bougent sans cesse : l'orbe jusqu'à sa pastille, sans toucher à l'horloge, le
    /// mini-lecteur pendant la lecture, et le film des nouveautés.
    pub fn live_areas(&self) -> [Option<Rect>; 3] {
        [Some(self.orb_rect().inset(-5.0)), self.music.live.map(|r| r.inset(-1.0)), self.update.film_area()]
    }

    /// Redessine seulement la zone `i` et le verre derrière elle.
    pub fn draw_live(&mut self, cv: &mut Canvas, i: usize, ox: f32, cut: f32, now: f64) {
        self.now = now;
        self.wall = crate::clock::now_ms();
        let keep = self.hits.len();
        cv.save();
        cv.translate(ox, -cut);
        if i == 2 {
            self.film_live(cv);
            cv.restore();
            return;
        }
        self.glass_shell(cv);
        match (i, self.music.live) {
            (0, _) => self.orb(cv, &self.orb_rect()),
            (_, Some(r)) => self.now_playing(cv, &r),
            _ => {}
        }
        cv.restore();
        self.hits.truncate(keep);
    }

    fn panel(&mut self, cv: &mut Canvas) {
        let open = self.state == State::Panel;
        let op = self.on(key("panel-op", 0), open, 350.0, Ease::Smooth);
        let tf = self.on(key("panel-tf", 0), open, 550.0, Ease::Smooth);
        if !open && op <= 0.003 {
            return;
        }
        let s = &self.m.settings;
        let r = Rect::new(PAD, INSET + BAR_H, s.width, s.panel_h);
        let g = self.fx(cv, &r, op, lerp(0.985, 1.0, tf), 0.0, lerp(-12.0, 0.0, tf));
        let line = Rect::new(r.x + 14.0, r.y, r.w - 28.0, 1.0);
        let hi = self.t.stroke_hi;
        cv.rule(line.x, line.y, line.w, Paint::Linear(line, 90.0, vec![(0.0, hi.fade(0.0)), (0.5, hi), (1.0, hi.fade(0.0))]));
        for tab in TABS {
            let active = tab == self.tab;
            let op = self.on(key("view-op", tab), active, 300.0, Ease::Smooth);
            let tf = self.on(key("view-tf", tab), active, 500.0, Ease::Smooth);
            if !active && op <= 0.003 {
                continue;
            }
            let g = self.fx(cv, &r, op, lerp(0.985, 1.0, tf), 0.0, lerp(12.0, 0.0, tf));
            let keep = self.hits.len();
            // Retrait de .view : 14px 16px
            let area = Rect::new(r.x + 16.0, r.y + 14.0, r.w - 32.0, r.h - 28.0);
            match tab {
                Tab::Today => self.today(cv, &area),
                Tab::Todo => self.tasks(cv, &area),
                Tab::Reminders => self.reminders(cv, &area),
                Tab::Timer => self.timer(cv, &area),
                Tab::Notes => self.notes(cv, &area),
                Tab::Settings => self.settings(cv, &area),
                Tab::Music => self.music(cv, &area),
                Tab::Chat => self.chat_view(cv, &area),
                Tab::Shelf => self.shelf_view(cv, &area),
            }
            if !active || !open {
                self.hits.truncate(keep);
            }
            self.fx_end(cv, g);
        }
        self.fx_end(cv, g);
    }

    /// Titre et sous-titre d'une vue. Renvoie l'ordonnée du contenu.
    fn view_head(&mut self, cv: &mut Canvas, a: &Rect, title: &str, sub: &str, back: bool) -> f32 {
        let mut x = a.x;
        if back {
            let b = Rect::new(x, a.y + 6.1, 30.0, 30.0);
            self.icon_button(cv, Act::Back, &b, "chevron", 90.0);
            x += 42.0;
        }
        let (fg, fg2) = (self.t.fg, self.t.fg2);
        cv.text(title, &TITLE_STYLE, x, a.y, 400.0, fg);
        cv.text(sub, &SUBTITLE_STYLE, x, a.y + 24.8, 420.0, fg2);
        a.y + 42.2 + 12.0
    }

    /// Icône flottante, titre et explication centrés. Renvoie l'ordonnée du bas.
    fn empty(&mut self, cv: &mut Canvas, a: &Rect, y: f32, icon: &'static str, title: &str, body: &str) -> f32 {
        let p = self.swing(1750.0);
        let r = Rect::new(a.cx() - 17.0, y + 32.0, 34.0, 34.0);
        cv.save();
        cv.translate(0.0, -6.0 * p);
        cv.rotate_at(-4.0 * p, r.cx(), r.cy());
        cv.icon(icon, &r, self.t.ink(), 2.0, false);
        cv.restore();
        let (fg, fg2) = (self.t.fg, self.t.fg2);
        cv.text_in(title, &text(14.0, 700), &Rect::new(a.x, r.bottom() + 10.0, a.w, 20.3), fg);
        // Paragraphe centré, 300 px de large au plus.
        let st = text(13.0, 400);
        let mut top = r.bottom() + 34.3;
        let mut line = String::new();
        for word in body.split(' ') {
            let next = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if cv.width(&next, &st) > 300.0 {
                cv.text_in(&line, &st, &Rect::new(a.x, top, a.w, 18.85), fg2);
                top += 18.85;
                line = word.to_string();
            } else {
                line = next;
            }
        }
        cv.text_in(&line, &st, &Rect::new(a.x, top, a.w, 18.85), fg2);
        top + 18.85
    }

    // -------------------------------------------------------------- éléments communs

    /// `.glass` : dégradé, liseré, reflet qui suit la souris.
    fn glass(&mut self, cv: &mut Canvas, r: &Rect, radius: f32, id: u64, fill: Option<Paint>, border: Option<Color>) {
        cv.shadow(r, radius, &[shadow(12.0, 30.0, -20.0, self.t.shadow)]);
        cv.fill(r, radius, fill.unwrap_or(linear(*r, 180.0, self.t.glass_a, self.t.glass_b)));
        let v = cv.to_view(r);
        let (mx, my) = self.mouse;
        let inside = v.intersect(&self.hit_clip.unwrap_or(v)).contains(mx, my);
        let glow = self.on(key("glow", id), inside, 400.0, Ease::Css);
        if glow > 0.003 {
            // La lueur garde sa dernière place pendant qu'elle s'éteint.
            let (kx, ky) = (key("gx", id), key("gy", id));
            if inside {
                self.marks.insert(kx, ((mx - v.x) / v.w * r.w) as f64);
                self.marks.insert(ky, ((my - v.y) / v.h * r.h) as f64);
            }
            let c = Color::WHITE.fade(0.13 * glow);
            let (gx, gy) = (r.x + self.mark(kx) as f32, r.y + self.mark(ky) as f32);
            cv.fill(r, radius, Paint::Radial(gx, gy, 220.0, vec![(0.0, c), (0.65, c.fade(0.0))]));
        }
        cv.border(r, radius, 1.0, border.unwrap_or(self.t.stroke));
        cv.shadow(&r.inset(1.0), radius - 1.0, &[inset(1.0, 0.0, self.t.stroke_hi)]);
    }

    /// `.icon-btn` : icône seule, fond au survol. `turn` = rotation de l'icône (degrés).
    fn icon_button(&mut self, cv: &mut Canvas, act: Act, r: &Rect, icon: &'static str, turn: f32) {
        let h = self.hover(&act);
        let c = self.t.fg.mix(h, self.t.fg2);
        self.icon_button_in(cv, act, r, icon, turn, c, h);
    }

    /// Comme `icon_button`, avec sa couleur `c` et l'opacité `h` du fond.
    #[allow(clippy::too_many_arguments)]
    fn icon_button_in(&mut self, cv: &mut Canvas, act: Act, r: &Rect, icon: &'static str, turn: f32, c: Color, h: f32) {
        let p = self.press(&act);
        self.button(cv, act, r);
        cv.save();
        cv.scale_at(p, p, r.cx(), r.cy());
        cv.fill(r, 10.0, self.t.hover.fade(h));
        cv.rotate_at(turn, r.cx(), r.cy());
        cv.icon(icon, &Rect::centered(r.cx(), r.cy(), 17.0, 17.0), c, 2.0, false);
        cv.restore();
    }

    /// Ligne d'une liste : apparition, départ vers la droite (`leave` de 0 à 1), opacité `dim`. Fermer par `fx_end`.
    fn row_fx(&mut self, cv: &mut Canvas, id: &str, r: &Rect, leave: f32, dim: f32) -> bool {
        let (mut op, mut scale) = (1.0 - leave, lerp(1.0, 0.95, leave));
        let pop = self.mark(key("pop", id));
        let p = self.anim(pop, 0.0, 450.0);
        if p < 1.0 {
            op *= Ease::Smooth.at(p);
            scale *= lerp(0.9, 1.0, Ease::Spring.at(p));
        }
        op *= self.tr(key("dim", id), dim, 300.0, Ease::Css);
        self.fx(cv, r, op, scale, 40.0 * leave, 0.0)
    }

    /// Décor d'un champ : fond, bord, halo quand il a le clavier.
    fn field_box(&mut self, cv: &mut Canvas, r: &Rect, f: usize, focused: bool) {
        let on = self.on(key("focus", f), focused, 250.0, Ease::Smooth);
        let a = self.t.accent;
        if on > 0.003 {
            cv.border(&r.inset(-3.0), 13.0, 3.2, a.fade(0.2 * on));
        }
        cv.fill(r, FIELD_RADIUS, self.t.field);
        cv.border(r, FIELD_RADIUS, 1.0, a.fade(0.65).mix(on, self.t.stroke));
    }

    /// `.chips button` : pastille de texte. Renvoie sa largeur.
    fn chip(&mut self, cv: &mut Canvas, act: Act, label: &str, x: f32, y: f32, on: bool) -> f32 {
        let st = text(12.0, 400);
        let r = Rect::new(x, y, cv.width(label, &st) + 21.6, 26.0);
        let (h, p) = (self.hover(&act), self.press(&act));
        let on = self.on(key("chip", &act), on, 200.0, Ease::Css);
        self.button(cv, act, &r);
        cv.save();
        cv.scale_at(p, p, r.cx(), r.cy());
        let t = &self.t;
        if on > 0.003 {
            cv.shadow(&r, 13.0, &[shadow(4.0, 14.0, -4.0, t.accent.fade(on))]);
        }
        cv.fill(&r, 13.0, t.accent.mix(on, t.hover.mix(h, t.glass_b)));
        cv.border(&r, 13.0, 1.0, t.stroke_hi.mix(h, t.stroke).fade(1.0 - on));
        cv.text_in(label, &st, &r, Color::WHITE.mix(on, t.fg.mix(h, t.fg2)));
        cv.restore();
        r.w
    }

    /// `.seg` : plusieurs choix côte à côte, un curseur sous celui qui est retenu.
    fn seg(&mut self, cv: &mut Canvas, r: &Rect, on: usize, items: Vec<(&str, Act)>) {
        cv.fill(r, 11.0, self.t.field);
        cv.border(r, 11.0, 1.0, self.t.stroke);
        let w = (r.w - 7.6) / items.len() as f32;
        let at = self.tr(key("seg", &items[0].1), on as f32, 550.0, Ease::Spring);
        let b = Rect::new(r.x + 3.8 + w * at, r.y + 3.8, w, 28.0);
        let white = Color::WHITE;
        cv.shadow(&b, 8.0, &[shadow(3.0, 10.0, -4.0, self.t.accent.fade(0.7))]);
        cv.fill(&b, 8.0, if self.t.dark { linear(b, 180.0, white.fade(0.2), white.fade(0.07)) } else { white.into() });
        cv.border(&b, 8.0, 1.0, self.t.stroke_hi);
        cv.shadow(&b.inset(0.8), 7.2, &[inset(1.0, 0.0, white.fade(0.3))]);
        for (i, (label, act)) in items.into_iter().enumerate() {
            let b = Rect::new(r.x + 3.8 + w * i as f32, r.y + 3.8, w, 28.0);
            let h = self.hover(&act);
            self.button(cv, act, &b);
            let c = if i == on { self.t.fg } else { self.t.fg.mix(h, self.t.fg2) };
            cv.text_in(label, &text(12.5, if i == on { 600 } else { 400 }), &b, c);
        }
    }

    /// `.ghost` : bouton discret.
    fn ghost(&mut self, cv: &mut Canvas, act: Act, label: &str, r: &Rect) {
        let (h, p) = (self.hover(&act), self.press(&act));
        self.button(cv, act, r);
        cv.save();
        cv.scale_at(p, p, r.cx(), r.cy());
        let t = &self.t;
        cv.fill(r, 10.0, t.hover.mix(h, t.glass_b));
        cv.border(r, 10.0, 1.0, t.stroke_hi.mix(h, t.stroke));
        cv.text_in(label, &text(13.0, 400), r, t.fg.mix(h, t.fg2));
        cv.restore();
    }

    /// `.toggle` : interrupteur de 40 × 24 ; `act` est celui de la ligne entière.
    fn toggle(&mut self, cv: &mut Canvas, act: &Act, r: &Rect, on: bool) {
        let down = self.pressed.as_ref() == Some(act) && self.is_hover(act);
        let fill = self.on(key("toggle-fill", act), on, 300.0, Ease::Css);
        let x = self.tr(key("toggle-x", act), if !on { 0.0 } else if down { 11.0 } else { 16.0 }, 450.0, Ease::Spring);
        let w = self.tr(key("toggle-w", act), if down { 23.0 } else { 18.0 }, 250.0, Ease::Smooth);
        let t = &self.t;
        cv.fill(r, 12.0, t.press.fade(1.0 - fill));
        cv.fill(r, 12.0, linear(*r, 90.0, t.accent.fade(fill), t.accent2.fade(fill)));
        let k = Color::rgba(0, 0, 0, 0.2);
        cv.shadow(r, 12.0, &[inset(1.0, 3.0, k)]);
        let knob = Rect::new(r.x + 3.0 + x, r.y + 3.0, w, 18.0);
        cv.shadow(&knob, 9.0, &[shadow(2.0, 6.0, 0.0, k.fade(1.5))]);
        cv.fill(&knob, 9.0, Color::WHITE);
    }

    /// Champ de texte sur une ligne, sans décor.
    fn input(&mut self, cv: &mut Canvas, f: usize, r: &Rect, st: &Style) {
        self.hit(cv, Act::Focus(f), r, Cursor::Text);
        let focused = self.focus == Some(f);
        let view = cv.to_view(r);
        let colors = (self.t.fg, self.t.fg3, self.t.accent.fade(0.45));
        self.fields[f].draw(cv, r, st, focused, (view.x, view.y), self.now, colors);
        if focused {
            if let Some(ms) = field::next_blink(self.now - self.fields[f].blink) {
                self.soon(ms);
            }
        }
    }

    /// Case ronde des tâches : se remplit de vert, la coche se dessine.
    fn check(&mut self, cv: &mut Canvas, id: &str, r: &Rect, done: bool, since: Option<f64>) {
        const GREEN: Color = Color::hex(0x3ddc84);
        let act = Act::TodoDone(id.into());
        self.button(cv, act.clone(), r);
        let on = done || since.is_some();
        let h = self.hover(&act);
        let grow = if self.is_hover(&act) { 1.1 } else { 1.0 };
        let mut k = self.tr(key("check", id), grow, 350.0, Ease::Spring) * self.press(&act);
        if let Some(s) = since {
            k *= lerp(0.9, 1.0, Ease::Spring.at(self.anim(s, 0.0, 400.0)));
        }
        let fill = self.on(key("check-fill", id), on, 250.0, Ease::Css);
        let draw = self.on(key("check-draw", id), on, 300.0, Ease::Smooth);
        cv.save();
        cv.scale_at(k, k, r.cx(), r.cy());
        let rad = r.w / 2.0;
        if fill > 0.003 {
            cv.shadow(r, rad, &[shadow(0.0, 12.0, -2.0, GREEN.fade(fill))]);
            cv.fill(r, rad, GREEN.fade(fill));
        }
        cv.border(r, rad, 2.0, GREEN.mix(h.max(fill), self.t.fg3));
        if draw > 0.01 {
            // « M20 6 9 17l-5-5 » : deux segments de 15,56 et 7,07 unités, tracés dans l'ordre.
            let (a, b) = (15.556f32, 7.071f32);
            let len = draw * (a + b);
            let u = (len / a).min(1.0);
            let mut segs = vec![Seg::Move(20.0, 6.0), Seg::Line(20.0 - 11.0 * u, 6.0 + 11.0 * u)];
            if len > a {
                let v = (len - a) / b;
                segs.push(Seg::Line(9.0 - 5.0 * v, 17.0 - 5.0 * v));
            }
            cv.translate(r.cx() - 6.5, r.cy() - 6.5);
            cv.scale_at(13.0 / 24.0, 13.0 / 24.0, 0.0, 0.0);
            cv.stroke_path(&segs, 3.0, Color::WHITE);
        }
        cv.restore();
    }

    /// Zone défilante : bords estompés, barre de défilement. `draw` renvoie la hauteur du contenu.
    fn scroller(&mut self, cv: &mut Canvas, a: &Rect, y: f32, draw: impl FnOnce(&mut Ui, &mut Canvas, &Rect) -> f32) {
        // .scroll : marge 0 -10px, retrait 6px 10px 10px.
        let r = Rect::new(a.x - 10.0, y, a.w + 20.0, a.bottom() - y);
        let off = self.tr(key("scroll", self.tab), self.scroll, 140.0, Ease::Smooth);
        self.hit_clip = Some(cv.to_view(&r));
        cv.fade_mask(&r, &[(r.y, 0.0), (r.y + 10.0, 1.0), (r.bottom() - 14.0, 1.0), (r.bottom(), 0.0)]);
        // La barre prend sa place, comme dans la page : le contenu se resserre.
        let bar = key("bar", self.tab);
        let gutter = if self.marks.contains_key(&bar) { 9.6 } else { 0.0 };
        let h = draw(self, cv, &Rect::new(a.x, r.y + 6.0 - off, a.w - gutter, r.h)) + 16.0;
        self.hit_clip = None;
        let max = (h - r.h).max(0.0);
        if (max > 0.5) != (gutter > 0.0) {
            if max > 0.5 { self.marks.insert(bar, 0.0); } else { self.marks.remove(&bar); }
            self.soon(1.0);
        }
        if max > 0.5 {
            let len = (r.h * r.h / h).max(24.0);
            let top = r.y + (r.h - len) * (off / max).clamp(0.0, 1.0);
            cv.fill(&Rect::new(r.right() - 7.0, top + 3.0, 4.0, len - 6.0), 2.0, self.t.press);
        }
        cv.pop();
        self.scroll_max = max;
        if self.scroll > max {
            self.scroll = max;
            self.soon(16.0);
        }
    }

    fn draw_toast(&mut self, cv: &mut Canvas) {
        let Some((msg, at)) = self.toast.clone() else { return };
        // Première image : partir de l'état caché pour que l'apparition soit animée.
        let on = self.now > at && self.now - at < 2400.0;
        let op = self.on(key("toast-op", 0), on, 300.0, Ease::Css);
        let tf = self.on(key("toast-tf", 0), on, 500.0, Ease::Spring);
        if on || self.now <= at {
            self.soon(if on { 2401.0 - (self.now - at) } else { 1.0 });
        } else if op <= 0.003 {
            self.toast = None;
            return;
        }
        let st = text(13.0, 600);
        let w = cv.width(&msg, &st) + 32.0;
        let panel_h = self.m.settings.panel_h;
        let y = if self.state == State::Bar { INSET + BAR_H - 46.0 } else { INSET + BAR_H + panel_h - 54.0 };
        let r = Rect::new(self.full_w() / 2.0 - w / 2.0, y, w, 36.85);
        let g = self.fx(cv, &r, op, lerp(0.9, 1.0, tf), 0.0, lerp(16.0, 0.0, tf));
        let (a, base) = (self.t.accent, Color::hex(0x1a1a24));
        cv.shadow(&r, 18.0, &[shadow(12.0, 30.0, -10.0, self.t.shadow), shadow(0.0, 24.0, -8.0, a)]);
        cv.fill(&r, 18.0, linear(r, 180.0, a.mix(0.55, base), a.mix(0.40, base)));
        cv.border(&r, 18.0, 1.0, self.t.stroke_hi);
        cv.text_in(&msg, &st, &r, Color::WHITE);
        self.fx_end(cv, g);
    }
}
