//! Le dock : états, animations, souris en haut de l'écran, repli automatique, raccourci, menu. Rien de
//! propre à un système ici : la fenêtre elle-même (`window.rs` sous Windows,
//! `linux/window.rs` sous Linux) affiche les images, donne la souris et les écrans, et range ses messages
//! dans une file (`push`) que la boucle vide : l'état du dock n'est jamais modifié deux fois en même temps.

use crate::appnotifs::{self, Watch};
use crate::engine::{self, Engine};
use crate::feed::{Feed, News};
use crate::gfx::{Canvas, Px, Surface};
use crate::lyrics::Finder;
use crate::media::Player;
use crate::model::Rec;
use crate::pc;
use crate::platform;
use crate::screen;
use crate::ui::{Cmd, Cursor, DropTo, Key, State, Tab, Ui, VoiceDo, BAR_H, INSET, MINI_H, PAD};
use crate::window::Host;
use std::cell::RefCell;
use std::sync::mpsc::Receiver;
use std::time::Instant;

const POLL_MS: f64 = 30.0;
/// Sans toucher à rien aussi longtemps, plus personne n'est devant le PC.
const AWAY_MS: f64 = 120_000.0;
/// Un code copié s'efface du presse-papiers au bout de ce temps.
const SECRET_MS: f64 = 120_000.0;

pub enum Event {
    Move(f32, f32),
    Leave,
    Down(bool),
    Up,
    RightDown,
    Wheel(f32),
    Key(Key, bool),
    Char(u16),
    Toggle,
    TrayOpen,
    TrayMenu,
    Screen,
    Taskbar,
    Close,
    News,
    /// quelque chose vient d'être copié
    Copied,
}

thread_local! {
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
}

/// Range un message de la fenêtre ; il sera traité par la boucle du dock.
pub fn push(e: Event) {
    EVENTS.with_borrow_mut(|q| q.push(e));
}

fn take_events() -> Vec<Event> {
    EVENTS.take()
}

// ------------------------------------------------------------------ géométrie

/// Rectangle de la fenêtre en px, centré sur `cx` ; peut dépasser au-dessus de l'écran.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Frame {
    cx: f32,
    top: f32,
    w: f32,
    h: f32,
}

struct Anim {
    from: Frame,
    to: Frame,
    start: f64,
    dur: f64,
    bounce: bool,
}

fn out_back(t: f32) -> f32 {
    let c = 1.15;
    1.0 + (c + 1.0) * (t - 1.0).powi(3) + c * (t - 1.0).powi(2)
}

fn in_out_cubic(t: f32) -> f32 {
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

struct Drag {
    x: i32,
    offset: f32,
}

pub struct Dock {
    host: Host,
    ui: Ui,
    cv: Option<Canvas>,
    surf: Option<Surface>,
    /// fils de fond : lecture en cours, paroles, notifications des autres applis
    feed: Feed,
    news: Receiver<News>,
    player: Player,
    finder: Finder,
    watch: Watch,
    apps: pc::AppWatch,
    voice: crate::voice::Voice,
    writer: crate::write::Writer,
    /// l'encoche « j'écoute » est voulue ; sinon, heure à partir de laquelle la pilule peut se ranger
    listening: bool,
    /// fermeture demandée par une mise à jour
    quit_at: Option<f64>,
    /// prochaine vérification automatique des mises à jour
    update_at: f64,
    listen_close: f64,
    app_tick: bool,
    engine: Engine,
    /// fils de la synchro, quand elle est activée
    relay: Option<crate::relay::Relay>,
    /// code copié, à effacer du presse-papiers à cette heure
    secret: Option<(Vec<u16>, f64)>,
    /// fichiers du téléphone en train d'arriver (identifiants)
    getting: Vec<String>,
    /// fichiers échangés avec des amis
    passes: crate::pass::Runner,
    /// questions du téléphone, répondues par Claude Code
    remote: crate::remote::Remote,
    monitor: isize,
    screen: Px,
    cursor: Cursor,
    scale: f32,
    clock: Instant,
    frame: Frame,
    anim: Option<Anim>,
    drag: Option<Drag>,
    /// endroit où le bouton gauche a été enfoncé
    press: Option<(i32, i32)>,
    /// bande de réception posée au bord haut
    band: bool,
    /// copie à regarder : heure, essais restants
    copied: Option<(f64, u8)>,
    /// dernière image dessinée pendant qu'un fichier quitte le dock
    out_frame: f64,
    fine_timer: bool,
    progress_start: f64,
    outside_since: Option<f64>,
    hold_until: f64,
    /// une ouverture sans la souris tient jusqu'au premier survol
    release_on_enter: bool,
    /// après un repli manuel, pas de réapparition avant que la souris parte
    wait_leave: bool,
    /// dernière place de la souris, et depuis quand
    moved: ((i32, i32), f64),
}

/// Qui rédige ce qui est dicté (« Dis-le, c'est écrit »).
fn brain(ui: &Ui) -> crate::write::Brain {
    match ui.m.settings.voice_write_by {
        "claude" => crate::write::Brain::Claude,
        _ => crate::write::Brain::Groq(ui.chat.auto_model(crate::chat::prompts::Route::Groq)),
    }
}

impl Dock {
    pub fn new(ui: Ui) -> Result<Dock, String> {
        let host = Host::new()?;
        let (feed, news) = Feed::new(host.waker());
        let mut watch = Watch::default();
        watch.set(ui.m.settings.app_notifs, &feed);
        let (mx, my) = host.mouse();
        let mut d = Dock {
            monitor: host.monitor_at(mx, my),
            host,
            player: Player::start(feed.clone(), ui.m.settings.music_source),
            finder: Finder::new(feed.clone()),
            watch,
            apps: pc::AppWatch::default(),
            voice: crate::voice::Voice::new(feed.clone(), ui.m.keys_dir().to_path_buf()),
            writer: crate::write::Writer::new(feed.clone(), ui.m.keys_dir().to_path_buf()),
            listening: false,
            quit_at: None,
            update_at: 0.0,
            listen_close: 0.0,
            app_tick: false,
            engine: Engine::new(feed.clone(), ui.m.keys_dir()),
            relay: None,
            secret: None,
            getting: Vec::new(),
            passes: Default::default(),
            remote: Default::default(),
            feed,
            news,
            ui,
            cv: None,
            surf: None,
            screen: Px::default(),
            cursor: Cursor::Arrow,
            scale: 1.0,
            clock: Instant::now(),
            frame: Frame { cx: 0.0, top: 0.0, w: 1.0, h: 1.0 },
            anim: None,
            drag: None,
            press: None,
            band: false,
            copied: None,
            out_frame: 0.0,
            fine_timer: false,
            progress_start: 0.0,
            outside_since: None,
            hold_until: 0.0,
            release_on_enter: false,
            wait_leave: false,
            moved: ((0, 0), 0.0),
        };
        d.read_screen();
        d.frame = d.target(State::Hidden);
        // Le mode Pro a besoin de savoir si Claude Code est là (page Aeria, carte « pas de clé »).
        d.engine.check();
        d.relay_start();
        d.host.accept_drops(&d.feed);
        d.sync_voice();
        d.voice.status();
        // Mises à jour : 8 s après le lancement si c'est dû (ou s'il faut y chercher les nouveautés d'une préversion).
        d.update_at = if d.ui.update_start() { 8000.0 } else { crate::updater::CHECK_EVERY as f64 };
        Ok(d)
    }

    fn now(&self) -> f64 {
        self.clock.elapsed().as_secs_f64() * 1000.0
    }
    fn px(&self, dip: f32) -> f32 {
        (dip * self.scale).round()
    }

    fn read_screen(&mut self) {
        let (screen, scale) = match self.host.monitor(self.monitor) {
            Some(m) => m,
            None => {
                // Écran débranché : retour à l'écran principal.
                self.monitor = self.host.primary();
                self.host.monitor(self.monitor).unwrap_or((Px { left: 0, top: 0, right: 1920, bottom: 1080 }, 1.0))
            }
        };
        self.screen = screen;
        if scale != self.scale {
            self.scale = scale;
            self.cv = None;
        }
    }

    fn state_w(&self, s: State) -> f32 {
        match s {
            State::Hidden => if self.ui.m.settings.mode == 1 { 150.0 } else { 300.0 },
            s => self.ui.shell(s).0,
        }
    }

    /// Décalage borné pour qu'un dock large de `w` reste entièrement sur l'écran (DIP).
    fn clamp_offset(&self, x: f32, w: f32) -> f32 {
        let room = (((self.screen.right - self.screen.left) as f32 / self.scale - w) / 2.0).max(0.0);
        x.clamp(-room, room)
    }

    fn center_x(&self, w: f32) -> f32 {
        let off = self.clamp_offset(self.ui.m.settings.dock_x, w);
        ((self.screen.left + self.screen.right) / 2) as f32 + self.px(off)
    }

    fn target(&self, s: State) -> Frame {
        let w = self.state_w(s);
        // Rangé, la fenêtre est complètement hors de l'écran.
        let hide = if s == State::Hidden { self.px(24.0) } else { 0.0 };
        Frame {
            cx: self.center_x(w),
            top: self.screen.top as f32 - self.px(INSET) - hide,
            w: self.px(w + 2.0 * PAD),
            h: self.px(INSET + self.ui.shell(s).1),
        }
    }

    /// Rectangle à l'écran de l'état `s`, sans les marges d'évasement.
    fn visible(&self, s: State) -> Px {
        let f = self.target(s);
        let half = (f.w / 2.0 - self.px(PAD)) as i32;
        Px { left: f.cx as i32 - half, top: self.screen.top, right: f.cx as i32 + half, bottom: (f.top + f.h) as i32 }
    }

    // -------------------------------------------------------------- états

    fn animate(&mut self, to: Frame, dur: f64, bounce: bool) {
        self.anim = Some(Anim { from: self.frame, to, start: self.now(), dur, bounce });
    }

    fn set_state(&mut self, s: State, force: bool) {
        let prev = self.ui.state;
        if s == prev && !force {
            return;
        }
        let now = self.now();
        self.outside_since = None;
        if s == State::Progress {
            self.progress_start = now;
        }
        let was_hidden = prev == State::Hidden && s != State::Hidden;
        if was_hidden {
            let (mx, my) = self.host.mouse();
            self.monitor = self.host.monitor_at(mx, my);
            self.read_screen();
            self.frame = self.target(State::Hidden);
            self.ui.rest();
            self.render(); // première image « caché » : les transitions partent de là
        }
        self.ui.set_state(s, now);
        let growing = s == State::Panel
            || (s == State::Bar && prev != State::Panel)
            || (matches!(s, State::Mini | State::Music | State::Listen) && matches!(prev, State::Hidden | State::Peek | State::Mini));
        let dur = match (prev, s) {
            (State::Panel, State::Bar) => 320.0,
            (_, State::Panel) => 420.0,
            (_, State::Bar) => 380.0,
            (_, State::Mini | State::Music | State::Listen) => 360.0,
            _ => 260.0,
        };
        self.animate(self.target(s), dur, growing);
        if was_hidden {
            self.render();
            self.host.show();
        }
    }

    fn fullscreen_app(&self) -> bool {
        self.host.fullscreen_app(&self.screen)
    }

    /// État de repos : mini-dock s'il a quelque chose à montrer, languette en mode 1, sinon caché.
    /// Devant une appli en plein écran, seule une notification se montre.
    fn rest_state(&self) -> State {
        if self.fullscreen_app() && !self.ui.has_notice() {
            State::Hidden
        } else if self.ui.mini_w > 0.0 {
            State::Mini
        } else if self.ui.m.settings.mode == 1 {
            State::Peek
        } else {
            State::Hidden
        }
    }

    fn hold(&mut self, ms: f64) {
        self.hold_until = self.now() + ms;
        self.release_on_enter = true;
    }

    fn open_panel(&mut self) {
        self.set_state(State::Panel, false);
        self.hold(self.ui.film_left().max(8000.0));
        self.host.activate();
    }

    fn hide_by_user(&mut self) {
        self.hold_until = 0.0;
        self.release_on_enter = false;
        self.wait_leave = true;
        self.set_state(self.rest_state(), false);
    }

    fn refresh_mini(&mut self) {
        let old = self.ui.shell(State::Mini);
        if self.ui.state == State::Hidden && !self.ui.has_notice() && self.fullscreen_app() {
            return; // rien ne se montrera : inutile de préparer de quoi dessiner
        }
        if !self.ui.wants_mini() {
            self.ui.mini_w = 0.0;
        } else if self.canvas() {
            if let Some(cv) = &mut self.cv {
                self.ui.measure_mini(cv);
            }
        }
        if self.ui.state == State::Mini && self.ui.mini_w > 0.0 && self.ui.shell(State::Mini) != old {
            self.animate(self.target(State::Mini), 320.0, false);
        }
    }

    /// Le morceau a changé : sa carte descend quelques secondes.
    fn reveal_music(&mut self) {
        if self.drag.is_some() || self.fullscreen_app() || !self.canvas() {
            return;
        }
        let old = self.ui.shell(State::Music);
        if let Some(cv) = &mut self.cv {
            self.ui.measure_card(cv);
        }
        if self.ui.state.open() {
            // Ouvert, le dock montre déjà le morceau : il reste seulement un peu plus longtemps.
        } else if self.ui.state != State::Music {
            self.set_state(State::Music, false);
        } else if self.ui.shell(State::Music) != old {
            self.animate(self.target(State::Music), 300.0, false);
        }
        self.hold(3000.0);
    }

    fn read_news(&mut self) {
        while let Ok(n) = self.news.try_recv() {
            let now = self.now();
            match n {
                News::Track(t, art) => self.ui.got_track(t, art, now),
                News::Lyrics(key, l) => self.ui.got_lyrics(&key, l),
                News::App(n) => self.ui.got_note(n, now),
                News::AppStatus(s) => self.ui.got_status(s, now),
                News::Wire(id, w) if crate::remote::owns(id) => {
                    if self.remote.wire(&mut self.ui.m, &mut self.ui.cmds, id, w) {
                        self.ui.synced();
                    }
                }
                News::Wire(id, w) => self.ui.chat_news(now, |c, d| c.wire(d, id, w)),
                News::Found(id, r) => self.ui.chat_news(now, |c, d| c.on_found(d, id, r)),
                News::Shot(id, r) => self.ui.chat_news(now, |c, d| c.on_shot(d, id, r)),
                News::Claude(found, version) => self.ui.chat_news(now, |c, _| c.claude_found(found, version)),
                News::Files(list) => self.ui.add_files(now, list),
                News::Dropping(on) => {
                    self.ui.set_dropping(on, now);
                    if on && self.ui.state != State::Panel {
                        self.open_panel();
                    }
                }
                News::DragAt(x, y) => self.ui.mouse_move(x as f32 / self.scale, y as f32 / self.scale),
                News::Dropped(list, (x, y)) => {
                    let to = self.ui.drop_to((x as f32 / self.scale, y as f32 / self.scale));
                    match to {
                        DropTo::Keep => self.ui.open_tab(Tab::Shelf),
                        DropTo::Ask => self.ui.open_tab(Tab::Chat),
                        DropTo::Friend(i) => self.ui.friend_drop(Some(i), list.clone(), now),
                        DropTo::Friends => self.ui.friend_drop(None, list.clone(), now),
                        DropTo::Phone => {}
                    }
                    self.open_panel();
                    if matches!(to, DropTo::Friend(_) | DropTo::Friends) {
                        continue;
                    }
                    if to == DropTo::Phone {
                        self.ui.direct_drop_files(list, now);
                        continue;
                    }
                    let ask = to == DropTo::Ask;
                    // Lire les fichiers peut prendre un moment : pas sur le fil de la fenêtre.
                    let feed = self.feed.clone();
                    std::thread::spawn(move || {
                        feed.send(if ask { News::Files(pc::read_files(&list)) } else { News::Kept(crate::shelf::read(&list)) });
                    });
                }
                News::Kept(items) => self.ui.kept(items, now),
                News::Photo(r) => self.ui.friend_photo(r, now),
                News::Picked(path) => self.ui.picked(now, path),
                News::AppStarted(app) => self.ui.app_started(now, &app),
                News::Voice(m) => self.ui.voice_news(now, m),
                News::Releases(list) => self.ui.got_releases(now, list),
                News::Update(s) => {
                    if s == crate::updater::Step::Restarting {
                        // Windows : l'installateur arrête et relance le dock, on se ferme proprement juste avant.
                        // Linux : le nouvel exécutable est en place, `main` le relance à la sortie.
                        self.quit_at = Some(now + 700.0);
                    }
                    self.ui.update_step(now, s);
                }
                News::VoiceDownloaded(e) => self.voice.downloaded(e),
                News::Listening(on) => self.set_listening(on),
                News::Write(id, s) => {
                    if self.writer.got(id, &s) {
                        self.ui.write_step(s, now);
                    }
                }
                News::Sync(e) => self.sync_news(e),
            }
        }
    }

    /// Réglages de la voix (un mode peut les changer) : sans effet s'ils n'ont pas bougé.
    fn sync_voice(&mut self) {
        let s = &self.ui.m.settings;
        let (on, model) = (s.voice_wake, s.voice_model);
        self.voice.set_engine(s.voice_engine == "groq");
        self.voice.set_model(model);
        self.voice.apply(on);
    }

    /// « Aeria » entendu (vrai) ou écoute finie : la pilule s'ouvre, ou peut se ranger dans 0,7 s.
    fn set_listening(&mut self, on: bool) {
        self.listening = on;
        if on {
            if self.ui.state.open() {
                return self.hold(9000.0);
            }
            if self.ui.state != State::Listen {
                self.ui.pill_reset();
            }
            self.set_state(State::Listen, false);
        } else if self.ui.state == State::Listen {
            self.listen_close = self.now() + 700.0;
        }
    }

    fn run_commands(&mut self) {
        self.sync_voice();
        self.host.watch_copies(self.ui.m.settings.clip_offer);
        self.host.stay_aside(self.ui.writing() && !self.ui.state.open());
        self.remote.poll(&mut self.ui.m, &mut self.ui.cmds);
        // Changements faits ici depuis le dernier passage : au fil d'envoi.
        let fresh = self.ui.m.sync_fresh();
        if let Some(r) = &self.relay {
            r.send(fresh);
            r.want_notes(self.ui.m.settings.phone_live());
        }
        for c in std::mem::take(&mut self.ui.cmds) {
            match c {
                Cmd::UpdateCheck => crate::updater::check(&self.feed, self.ui.m.settings.update_dev),
                Cmd::Update(tag) => crate::updater::install(&self.feed, &tag),
                Cmd::Chime => {
                    if self.ui.m.settings.sound {
                        platform::chime();
                    }
                }
                Cmd::Knock => {
                    if self.ui.m.settings.sound {
                        platform::play(crate::sound::knock());
                    }
                }
                Cmd::Voice(v) => match v {
                    VoiceDo::Listen => self.voice.listen(),
                    VoiceDo::Cancel => self.voice.cancel(),
                    VoiceDo::Status => self.voice.status(),
                    VoiceDo::Download(m) => self.voice.download(m),
                    VoiceDo::Delete(m) => self.voice.delete(m),
                },
                Cmd::Write(d) => self.writer.order(d, || brain(&self.ui)),
                Cmd::Open => self.open_panel(),
                Cmd::Bar => self.set_state(State::Bar, false),
                Cmd::Hide => self.hide_by_user(),
                Cmd::Pin(on) => self.ui.pinned = on,
                Cmd::Mini => self.refresh_mini(),
                Cmd::Resize => self.animate(self.target(self.ui.state), 320.0, false),
                Cmd::Reveal => self.reveal_music(),
                Cmd::Media(d) => self.player.send(d),
                Cmd::Lyrics(t) => self.finder.find(t),
                Cmd::NoLyrics => self.finder.stop(),
                Cmd::Notifs(on) => self.watch.set(on, &self.feed),
                Cmd::OpenApp(id) => appnotifs::open_app(&id),
                Cmd::Link(url) => appnotifs::open(url),
                Cmd::Http(a) => self.engine.http(a),
                Cmd::Claude(j) => self.engine.claude(j),
                Cmd::Cancel(id) => self.engine.cancel(id),
                Cmd::ClaudeCheck => self.engine.check(),
                Cmd::ClaudeLogin => engine::login(),
                Cmd::Search { id, words, ext, from, to } => pc::search(&self.feed, id, &words, &ext, &from, &to),
                Cmd::Shot { id, file } => screen::capture(&self.feed, id, file, self.host.owner()),
                // L'adresse vient souvent d'une réponse d'IA : une page web, jamais un programme ou un fichier.
                Cmd::Url(url) if ["https://", "http://"].iter().any(|p| url.starts_with(p)) => appnotifs::open(&url),
                Cmd::Url(_) => {}
                Cmd::Copy(t) => platform::set_clipboard(&t.encode_utf16().collect::<Vec<_>>()),
                Cmd::Secret(t) => {
                    let t: Vec<u16> = t.encode_utf16().collect();
                    platform::set_secret(&t);
                    self.secret = Some((t, self.now() + SECRET_MS));
                }
                Cmd::Phone(v) => {
                    if let Some(a) = crate::relay::Account::load(self.ui.m.keys_dir()) {
                        crate::relay::tell_phone(a, v);
                    }
                }
                Cmd::File(path) => pc::open_file(&path),
                Cmd::Steps(steps) => {
                    let player = self.player.clone();
                    pc::run_steps(steps, self.ui.music_playing(), move |d| player.send(d));
                }
                Cmd::DragOut(ids) => self.drag_out(ids),
                Cmd::Attach => pc::pick_files(&self.feed, self.host.owner()),
                Cmd::Photo => pc::pick_photo(&self.feed, self.host.owner()),
                Cmd::Pick => pc::pick(&self.feed, self.host.owner()),
                Cmd::SyncJoin { email, password, new } => crate::relay::join(&self.feed, crate::relay::HOST.into(), email, password, new),
                Cmd::SyncPair => match crate::relay::Account::load(self.ui.m.keys_dir()) {
                    Some(a) => crate::relay::invite(&self.feed, a, "téléphone"),
                    None => self.sync_news(crate::relay::Event::Invite(Err("accès à la synchro introuvable".into()))),
                },
                Cmd::SyncPassword { old, new } => match crate::relay::Account::load(self.ui.m.keys_dir()) {
                    Some(a) => {
                        // Rien ne doit partir avec l'ancienne clé pendant ce temps ; la synchro reprend après.
                        self.relay = None;
                        crate::relay::rekey(&self.feed, a, old, new);
                    }
                    None => self.sync_news(crate::relay::Event::Rekeyed(Err("accès à la synchro introuvable".into()))),
                },
                Cmd::SyncDevices(remove) => match crate::relay::Account::load(self.ui.m.keys_dir()) {
                    Some(a) => crate::relay::devices(&self.feed, a, remove),
                    None => self.sync_news(crate::relay::Event::Devices(Err("accès à la synchro introuvable".into()))),
                },
                Cmd::Store(paths) => match crate::relay::Account::load(self.ui.m.keys_dir()) {
                    Some(a) => crate::relay::send_files(&self.feed, a, paths),
                    None => self.sync_news(crate::relay::Event::FileSent(Err("Accès à la synchro introuvable".into()))),
                },
                Cmd::Pass(d) => {
                    let a = crate::relay::Account::load(self.ui.m.keys_dir());
                    self.passes.run(&self.feed, a, platform::downloads().map(|d| d.join("Aeria")), d);
                }
                Cmd::Social { method, path, body, want } => match crate::relay::Account::load(self.ui.m.keys_dir()) {
                    Some(a) => crate::relay::social(&self.feed, a, method, path, body, want),
                    None => self.sync_news(crate::relay::Event::Social(want, Err("accès à la synchro introuvable".into()))),
                },
                Cmd::SyncStop => {
                    self.relay = None;
                    if let Some(a) = crate::relay::Account::load(self.ui.m.keys_dir()) {
                        crate::relay::leave(a);
                    }
                    crate::relay::Account::forget(self.ui.m.keys_dir());
                    self.ui.m.sync_stop();
                    self.ui.friends_stop();
                }
                Cmd::Quit => self.quit(),
            }
        }
    }

    // -------------------------------------------------------------- synchro

    /// Lance les fils de synchro si elle est activée et que l'accès est là.
    fn relay_start(&mut self) {
        self.relay = None;
        if !self.ui.m.sync_on() {
            return;
        }
        let Some(a) = crate::relay::Account::load(self.ui.m.keys_dir()) else { return };
        self.ui.sync.email = a.email.clone();
        self.ui.friends_start(a.keys());
        let r = crate::relay::Relay::start(a, self.ui.m.sync_seen(), self.ui.m.settings.phone_live(), self.feed.clone());
        r.send(self.ui.m.sync_outbox());
        self.relay = Some(r);
    }

    /// Va chercher les fichiers partagés sur le téléphone, sauf ceux qui arrivent déjà.
    fn get_files(&mut self) {
        let new: Vec<_> = self.ui.m.pc_files.iter().filter(|f| !self.getting.iter().any(|g| g == f.s("id"))).cloned().collect();
        if new.is_empty() {
            return;
        }
        let Some(a) = crate::relay::Account::load(self.ui.m.keys_dir()) else { return };
        let Some(dir) = platform::downloads() else { return eprintln!("Dossier Téléchargements introuvable") };
        self.getting.extend(new.iter().map(|f| f.s("id").to_string()));
        crate::relay::get_files(&self.feed, a, dir.join("Aeria"), new);
    }

    fn sync_news(&mut self, e: crate::relay::Event) {
        use crate::relay::Event;
        let now = self.now();
        let s = &mut self.ui.sync;
        match e {
            // Réponses arrivées après « Désactiver » : elles ne concernent plus personne.
            Event::Refused | Event::Devices(_) | Event::Removed(_) | Event::Rekeyed(_) | Event::Stuck(_) | Event::Circle(_) | Event::Phone(_) | Event::Social(..) | Event::Pass(..) if !self.ui.m.sync_on() => {}
            Event::Sent(c) => self.ui.m.sync_sent(&c),
            Event::Got(c, last) => {
                if self.ui.m.absorb(&c, last) {
                    self.ui.synced();
                    self.ui.orders(now);
                    self.ui.direct_tick(now);
                }
                self.get_files();
            }
            Event::Online(on) => {
                s.online = Some(on);
                if on {
                    s.devices_at = 0.0;
                    self.get_files();
                }
            }
            Event::Stuck(why) => s.stuck = why,
            Event::Phone(v) => {
                self.ui.away |= platform::locked();
                self.ui.phone_note(&v, now);
            }
            Event::Rekeyed(r) => {
                s.busy = false;
                match r {
                    Ok(a) if a.save(self.ui.m.keys_dir()) => s.password_done(),
                    Ok(_) => s.error = Some("Mot de passe changé, mais pas enregistré ici : désactive puis reconnecte-toi".into()),
                    Err(e) => s.error = Some(e),
                }
                self.relay_start();
            }
            Event::Refused => {
                s.refused = true;
                self.relay = None;
            }
            Event::Joined(Ok(a), new) => {
                s.busy = false;
                if !a.save(self.ui.m.keys_dir()) {
                    s.error = Some("Impossible d'enregistrer l'accès à la synchro".into());
                    return;
                }
                (s.refused, s.devices, s.devices_at) = (false, None, 0.0);
                self.ui.m.sync_start(!new);
                self.relay_start();
            }
            Event::Joined(Err(e), _) | Event::Invite(Err(e)) => {
                s.busy = false;
                s.error = Some(e);
            }
            Event::Invite(Ok(link)) => {
                s.show_link(&link);
                s.devices_at = 0.0;
            }
            Event::Devices(r) => s.got_devices(r),
            Event::Removed(r) => s.removed(r),
            Event::Sending(name, pct) => self.ui.phone_sending(&name, pct, now),
            Event::FileSent(r) => self.ui.phone_sent(r, now),
            Event::FileGot(id, r) => {
                self.getting.retain(|g| *g != id);
                if let Some(path) = self.ui.phone_got(&id, r, now) {
                    // L'original est dans Téléchargements ; l'étagère le garde à portée de main.
                    if crate::shelf::ON {
                        let kept = crate::shelf::read(&[path]);
                        self.ui.m.shelf_add(kept);
                        self.refresh_mini();
                    }
                }
            }
            Event::Pass(id, n) => {
                if !matches!(n, crate::pass::News::Pct(_)) {
                    self.passes.stop(&id);
                }
                let paths = match self.ui.direct_pass(&id, n, now) {
                    Ok(paths) => paths,
                    Err(n) => self.ui.friends_pass(&id, n, now),
                };
                if crate::shelf::ON && !paths.is_empty() {
                    let kept = crate::shelf::read(&paths);
                    self.ui.m.shelf_add(kept);
                    self.refresh_mini();
                }
            }
            Event::Circle(v) => self.ui.friends_news(&v, now),
            Event::Social(want, r) => self.ui.friends_done(want, r, now),
            Event::FileLater(id) => self.getting.retain(|g| *g != id),
        }
        self.ui.next = 0.0;
    }

    // -------------------------------------------------------------- étagère

    /// Des fichiers de l'étagère partent avec la souris ; rend la main quand ils sont déposés (ou pas).
    fn drag_out(&mut self, ids: Vec<String>) {
        let (mut found, mut paths) = (Vec::new(), Vec::new());
        for f in self.ui.m.shelf.iter().filter(|f| ids.iter().any(|i| i == f.s("id"))) {
            let path = std::path::PathBuf::from(f.s("path"));
            if path.exists() {
                found.push(f.s("id").to_string());
                paths.push(path);
            }
        }
        if paths.is_empty() {
            return self.ui.shelf_missing();
        }
        let dropped = crate::window::drag_out(self.host.owner(), &paths, &mut || self.drag_tick());
        let now = self.now();
        self.outside_since = None;
        self.ui.mouse_leave();
        self.ui.dragged_out(&found, dropped, now);
    }

    /// Pendant ce temps, la boucle du dock est arrêtée : il se range dès que la souris l'a quitté, pour ne pas
    /// cacher l'endroit où déposer.
    fn drag_tick(&mut self) {
        let (now, p) = (self.now(), self.host.mouse());
        if self.ui.state.open() && !self.ui.pinned {
            if self.visible(self.ui.state).contains(p.0, p.1, self.px(12.0) as i32) {
                self.outside_since = None;
            } else if now - *self.outside_since.get_or_insert(now) >= 120.0 {
                self.set_state(self.rest_state(), false);
            }
        }
        let shown = self.ui.state != State::Hidden || self.anim.is_some();
        if shown && (self.anim.is_some() || now >= self.ui.next) && now >= self.out_frame + 15.0 {
            self.out_frame = now;
            self.step(now);
            if self.ui.state != State::Hidden || self.anim.is_some() {
                self.render();
            }
        }
    }

    /// Un fichier peut-être tenu à la souris monte vers le bord haut : une bande l'y attend, le dock étant caché.
    /// Un glisser parti du haut de l'écran (onglet, barre de titre) n'est pas un fichier.
    fn place_band(&mut self, p: (i32, i32), near: bool) {
        let from = self.screen.top + self.px(48.0) as i32;
        let held = self.press.is_some_and(|s| s.1 > from);
        let want = crate::shelf::ON && held && near && p.1 < from && !self.ui.state.open();
        if want == self.band {
            return;
        }
        self.band = want;
        let half = self.px(self.ui.m.settings.width) as i32 / 2;
        let (cx, top) = (self.center_x(self.ui.m.settings.width) as i32, self.screen.top);
        let r = Px { left: cx - half, top, right: cx + half, bottom: top + self.px(8.0) as i32 };
        self.host.band(want.then_some(r));
    }

    // -------------------------------------------------------------- souris

    /// Toutes les 30 ms : bord haut de l'écran, survol, repli automatique.
    fn poll(&mut self) {
        let p = self.host.mouse();
        if p != self.moved.0 {
            self.moved = (p, self.now());
        }
        if self.drag.is_some() {
            return self.drag_step(p);
        }
        let state = self.ui.state;
        if !state.open() && !matches!(state, State::Music | State::Listen) && self.anim.is_none() {
            let m = self.host.monitor_at(p.0, p.1);
            if m != self.monitor {
                self.monitor = m;
                self.read_screen();
                if state != State::Hidden {
                    self.frame = self.target(State::Hidden);
                    self.set_state(self.rest_state(), true);
                }
                return;
            }
        }
        let now = self.now();
        let cfg = self.ui.m.settings.clone();
        let m = self.screen;
        let cx = self.center_x(self.state_w(state)) as i32;
        let half = self.px(cfg.width) as i32 / 2;
        let fullscreen = self.fullscreen_app();
        let pressed = self.host.pressed(false);
        self.press = if pressed { self.press.or(Some(p)) } else { None };
        let near = (cx - half..=cx + half).contains(&p.0)
            && (!fullscreen || cfg.fullscreen_reveal)
            && !self.host.any_monitor_at(p.0, m.top - 1);
        self.place_band(p, near);
        // Un vrai bord : pas d'autre écran juste au-dessus (sinon la souris ne fait que passer).
        let at_top = (m.top - 2..=m.top + 1).contains(&p.1)
            && (cx - half..=cx + half).contains(&p.0)
            && !self.host.any_monitor_at(p.0, m.top - 1);
        let tab = self.visible(if state == State::Mini { State::Mini } else { State::Peek });
        // Une alerte a ses boutons : la survoler n'ouvre pas la barre, qui la remplacerait sous la souris.
        let alert = state == State::Mini && self.ui.pill_has_buttons();
        let over_tab = cfg.mode == 1 && !fullscreen && !alert && tab.contains(p.0, p.1, self.px(5.0) as i32);
        let mut reveal = (at_top || over_tab) && !pressed && (!fullscreen || cfg.fullscreen_reveal);
        if self.wait_leave {
            self.wait_leave = reveal;
            reveal = false;
        }
        let open = if cfg.reveal_delay <= 0 || cfg.mode == 1 { State::Bar } else { State::Progress };
        match state {
            State::Hidden | State::Peek | State::Mini => {
                let rest = self.rest_state();
                if rest != state {
                    self.set_state(rest, false);
                } else if reveal {
                    self.set_state(open, false);
                }
            }
            State::Progress => {
                if !at_top {
                    self.set_state(self.rest_state(), false);
                } else if now - self.progress_start >= cfg.reveal_delay as f64 {
                    self.set_state(State::Bar, false);
                }
            }
            State::Listen => {
                if reveal && !self.visible(state).contains(p.0, p.1, self.px(8.0) as i32) {
                    self.set_state(State::Bar, false);
                } else {
                    let grace = !self.listening && now >= self.listen_close;
                    if self.ui.pill_over(now, grace) {
                        self.set_state(self.rest_state(), false);
                    }
                }
            }
            State::Music if reveal && !self.visible(state).contains(p.0, p.1, self.px(8.0) as i32) => {
                self.set_state(State::Bar, false);
            }
            State::Music | State::Bar | State::Panel => {
                let inside = self.visible(state).contains(p.0, p.1, self.px(8.0) as i32) || (at_top && state != State::Music);
                if inside && self.release_on_enter {
                    self.release_on_enter = false;
                    self.hold_until = 0.0;
                }
                let focused = state != State::Music && self.host.active();
                if inside || self.ui.pinned || focused || now < self.hold_until {
                    self.outside_since = None;
                } else {
                    let since = *self.outside_since.get_or_insert(now);
                    if now - since >= cfg.hide_delay as f64 {
                        self.set_state(self.rest_state(), false);
                    }
                }
            }
        }
    }

    /// « Dis-le, c'est écrit » : suit la touche, et montre la pastille dès qu'elle est tenue.
    fn write_tick(&mut self, now: f64) {
        if !self.ui.m.settings.voice_write {
            return self.writer.off();
        }
        // En plein écran (jeu, film), la touche ne nous concerne pas ; pendant une commande vocale, le micro est pris.
        let full = self.fullscreen_app();
        let free = !full && self.drag.is_none() && !self.listening && self.ui.state != State::Listen;
        let ui = &self.ui;
        let Some(s) = self.writer.tick(now, ui.m.settings.voice_write_key, free, || brain(ui)) else { return };
        let started = matches!(s, crate::write::Signal::Started);
        self.ui.write_signal(s, now);
        if started {
            self.refresh_mini();
            if matches!(self.ui.state, State::Hidden | State::Peek | State::Progress | State::Music) {
                self.set_state(self.rest_state(), false);
            }
        }
        self.run_commands();
    }

    /// Regarde ce qui vient d'être copié ; rien n'est lu si rien ne peut se montrer (dock ouvert, plein écran).
    fn read_copy(&mut self, now: f64) {
        let Some((at, tries)) = self.copied.filter(|c| now >= c.0) else { return };
        self.copied = None;
        if !self.ui.may_offer() || self.fullscreen_app() {
            return;
        }
        match platform::copied() {
            platform::Copy::Text(t) => {
                self.ui.copied(&t, now);
                self.run_commands();
            }
            platform::Copy::Busy if tries > 1 => self.copied = Some((at + 60.0, tries - 1)),
            _ => {}
        }
    }

    /// Clic droit maintenu : le dock suit la souris horizontalement.
    fn drag_step(&mut self, p: (i32, i32)) {
        if !self.host.pressed(true) {
            self.drag = None;
            self.outside_since = None;
            self.ui.m.set_dock_x(self.ui.m.settings.dock_x);
            return;
        }
        let Some(d) = &self.drag else { return };
        let mut off = d.offset + ((p.0 - d.x) as f32 / self.scale).round();
        if off.abs() < 12.0 {
            off = 0.0; // aimant au centre de l'écran
        }
        off = self.clamp_offset(off, self.state_w(self.ui.state));
        if off != self.ui.m.settings.dock_x {
            self.ui.m.settings.dock_x = off;
            self.frame = self.target(self.ui.state);
            self.ui.next = 0.0;
        }
    }

    fn quit(&mut self) {
        if let Some((t, _)) = self.secret.take() {
            platform::clear_secret(&t);
        }
        self.ui.flush();
        self.voice.shutdown();
        self.host.close();
    }

    fn menu(&mut self) {
        let cmd = self.host.menu(self.ui.pinned);
        match cmd {
            1 => self.open_panel(),
            2 => {
                self.ui.pinned = !self.ui.pinned;
                if self.ui.pinned && self.ui.state != State::Panel {
                    self.set_state(State::Bar, false);
                }
            }
            3 => {
                self.ui.open_tab(Tab::Settings);
                self.open_panel();
            }
            4 => self.quit(),
            _ => {}
        }
    }

    fn handle(&mut self, e: Event) {
        match e {
            Event::Move(x, y) => {
                self.ui.mouse_move(x / self.scale, y / self.scale);
                if self.ui.cursor() != self.cursor {
                    self.cursor = self.ui.cursor();
                    self.host.set_cursor(self.cursor);
                }
            }
            Event::Leave => self.ui.mouse_leave(),
            Event::Down(double) => self.ui.mouse_down(double),
            Event::Up => self.ui.mouse_up(),
            Event::RightDown => {
                if self.ui.can_drag() && self.host.pressed(true) {
                    self.anim = None; // saisi en pleine animation, le dock prend sa taille finale
                    self.frame = self.target(self.ui.state);
                    self.drag = Some(Drag { x: self.host.mouse().0, offset: self.ui.m.settings.dock_x });
                }
            }
            Event::Wheel(d) => self.ui.wheel(d),
            Event::Key(k, shift) => self.ui.key(k, shift),
            Event::Char(c) => self.ui.char(c),
            Event::Toggle => {
                if self.ui.state == State::Panel && self.host.active() {
                    self.hide_by_user();
                } else {
                    self.open_panel();
                    self.ui.focus_ask();
                }
            }
            Event::TrayOpen => self.open_panel(),
            Event::TrayMenu => self.menu(),
            Event::Screen => {
                self.read_screen();
                self.anim = None;
                self.frame = self.target(self.ui.state);
                self.ui.next = 0.0;
            }
            Event::Taskbar => self.host.tray_add(),
            Event::Close => self.hide_by_user(),
            Event::News => self.read_news(),
            // Un peu plus tard : certaines applis copient en plusieurs fois et gardent la main un instant.
            Event::Copied => self.copied = Some((self.now() + 120.0, 5)),
        }
        self.run_commands();
    }

    // -------------------------------------------------------------- images

    /// Prépare le moteur de dessin. Il n'existe que lorsque quelque chose est à l'écran.
    fn canvas(&mut self) -> bool {
        if self.cv.is_none() {
            match Canvas::new(self.scale) {
                Ok(c) => self.cv = Some(c),
                Err(e) => eprintln!("Moteur de dessin indisponible : {e}"),
            }
        }
        self.cv.is_some()
    }

    fn step(&mut self, now: f64) {
        let Some(a) = &self.anim else { return };
        let t = ((now - a.start) / a.dur).clamp(0.0, 1.0) as f32;
        let e = if a.bounce { out_back(t) } else { in_out_cubic(t) };
        let mix = |x: f32, y: f32| (x + (y - x) * e).round();
        let (f, to) = (a.from, a.to);
        self.frame = Frame { cx: mix(f.cx, to.cx), top: mix(f.top, to.top), w: mix(f.w, to.w), h: mix(f.h, to.h) };
        if t >= 1.0 {
            self.frame = to;
            self.anim = None;
            if self.ui.state == State::Hidden {
                self.sleep();
            } else if self.surf.as_ref().is_some_and(|s| s.h as f32 > to.h * 1.5 || s.w as f32 > to.w * 1.5) {
                self.surf = None; // la surface était à la taille du panneau : on la refait à la bonne taille
                if self.ui.state == State::Mini {
                    // Le mini-dock peut rester affiché des heures : textes et ombres du panneau ne lui servent pas.
                    self.cv = None;
                    platform::trim();
                }
            }
        }
    }

    /// Caché : on rend tout ce qui sert à dessiner.
    fn sleep(&mut self) {
        self.host.hide();
        self.surf = None;
        self.cv = None;
        self.ui.rest();
        platform::trim();
    }

    fn render(&mut self) {
        let now = self.now();
        let f = self.frame;
        // Ce qui dépasse au-dessus de l'écran n'est ni dessiné ni affiché (un autre écran peut s'y trouver).
        let cut = (self.screen.top as f32 - f.top).max(0.0);
        let (w, h) = (f.w.max(1.0) as i32, (f.h - cut) as i32);
        if !self.canvas() {
            self.ui.next = now + 1000.0;
            return;
        }
        if self.surf.as_ref().is_none_or(|s| s.w < w || s.h < h) {
            // Pendant une animation, on prend d'emblée la plus grande taille utile.
            let big = self.anim.as_ref().map_or((w, h), |a| {
                (a.from.w.max(a.to.w) as i32 + 8, (a.from.h.max(a.to.h) - self.px(INSET)) as i32 + 24)
            });
            self.surf = None;
            self.surf = Surface::new(w.max(big.0), h.max(big.1)).ok();
        }
        let (Some(cv), Some(s)) = (&mut self.cv, &self.surf) else { return };
        let ox = ((w as f32 - self.ui.full_w() * self.scale) / 2.0).round() / self.scale;
        let ok = cv.begin(s, &Px { left: 0, top: 0, right: w, bottom: h.max(1) }).and_then(|()| {
            self.ui.draw(cv, ox, cut / self.scale, now);
            cv.end()
        });
        if ok.is_err() {
            self.cv = None; // refait à la prochaine image
            self.ui.next = now + 100.0;
            return;
        }
        if h > 0 {
            self.present(w, h, cut, None);
        }
    }

    /// Image où seuls l'orbe, le mini-lecteur et le film des nouveautés ont bougé.
    fn render_live(&mut self) {
        let now = self.now();
        let f = self.frame;
        let cut = (self.screen.top as f32 - f.top).max(0.0);
        let (w, h) = (f.w as i32, (f.h - cut) as i32);
        let (Some(cv), Some(s)) = (&mut self.cv, &self.surf) else { return self.ui.next = now };
        let ox = ((w as f32 - self.ui.full_w() * self.scale) / 2.0).round() / self.scale;
        let k = self.scale;
        let mut all: Option<Px> = None;
        for (i, a) in self.ui.live_areas().into_iter().enumerate() {
            let Some(a) = a else { continue };
            let dirty = Px {
                left: ((a.x + ox) * k).floor() as i32,
                top: (a.y * k - cut).floor() as i32,
                right: ((a.right() + ox) * k).ceil() as i32,
                bottom: (a.bottom() * k - cut).ceil() as i32,
            };
            let ok = cv.begin(s, &dirty).and_then(|()| {
                self.ui.draw_live(cv, i, ox, cut / k, now);
                cv.end()
            });
            if ok.is_err() {
                return self.ui.next = now;
            }
            let u = all.unwrap_or(dirty);
            all = Some(Px {
                left: u.left.min(dirty.left),
                top: u.top.min(dirty.top),
                right: u.right.max(dirty.right),
                bottom: u.bottom.max(dirty.bottom),
            });
        }
        self.present(w, h, cut, all);
    }

    /// Montre l'image ; `dirty` = seule partie qui a changé.
    fn present(&self, w: i32, h: i32, cut: f32, dirty: Option<Px>) {
        let (Some(s), f) = (&self.surf, self.frame) else { return };
        self.host.present(s, (f.cx - f.w / 2.0) as i32, (f.top + cut) as i32, w, h, dirty);
    }

    // -------------------------------------------------------------- boucle

    pub fn run(mut self) {
        let (mut next_poll, mut next_tick) = (0.0, 0.0);
        let mut last = -1000.0;
        // Petite démonstration au lancement : le dock descend puis remonte.
        self.refresh_mini();
        self.set_state(State::Bar, false);
        self.hold(2600.0);
        // Mesures (données d'essai seulement) : `AERIA_PANEL=1` ouvre et épingle le panneau.
        if crate::store::trial() && std::env::var_os("AERIA_PANEL").is_some() {
            self.ui.pinned = true;
            self.open_panel();
        }
        // Essai : `AERIA_FILM=1` montre le dernier film des nouveautés, comme après une mise à jour.
        if crate::store::trial() && std::env::var_os("AERIA_FILM").is_some() {
            self.ui.film_open();
            self.open_panel();
        }
        loop {
            let now = self.now();
            let visible = self.ui.state != State::Hidden || self.anim.is_some();
            let frame_at = if !visible {
                f64::INFINITY
            } else if self.anim.is_some() {
                last + 15.0
            } else {
                self.ui.next.min(self.ui.orb_next).max(last + 15.0)
            };
            // Minuterie précise seulement tant que quelque chose bouge vite.
            let fast = frame_at - now < 20.0;
            if fast != self.fine_timer {
                self.fine_timer = fast;
                self.host.fine_timer(fast);
            }
            let wait = frame_at.min(next_poll).min(next_tick) - now;
            if !self.host.wait(wait.clamp(0.0, 1000.0).ceil() as u32) {
                return;
            }
            for e in take_events() {
                self.handle(e);
            }
            let now = self.now();
            if now >= next_poll {
                next_poll = now + POLL_MS;
                self.poll();
                self.write_tick(now);
                self.read_copy(now);
            }
            if now >= next_tick {
                // Calé sur le changement de seconde, comme l'horloge et le minuteur.
                next_tick = now + 1005.0 - (crate::clock::now_ms() % 1000) as f64;
                self.ui.away = platform::idle_ms().unwrap_or(now - self.moved.1) > AWAY_MS;
                self.ui.away |= self.ui.code_waits() && platform::locked();
                if self.secret.as_ref().is_some_and(|(t, at)| now >= *at && platform::clear_secret(t)) {
                    self.secret = None;
                }
                if self.ui.tick(now) && self.ui.m.settings.sound {
                    platform::chime();
                }
                if self.quit_at.is_some_and(|t| now >= t) {
                    self.quit_at = None;
                    self.quit();
                }
                if now >= self.update_at {
                    self.update_at = now + crate::updater::CHECK_EVERY as f64;
                    if !crate::updater::is_dev() && (self.ui.m.settings.update_check || self.ui.update.wants_notes()) {
                        crate::updater::check(&self.feed, self.ui.m.settings.update_dev);
                    }
                }
                // Applis qui démarrent un mode : un coup d'œil aux processus toutes les deux secondes.
                self.app_tick = !self.app_tick;
                if self.app_tick {
                    self.apps.set(self.ui.m.watched_apps());
                    for app in self.apps.started() {
                        self.ui.app_started(now, &app);
                    }
                }
                self.run_commands();
            }
            if visible && now >= frame_at {
                last = now;
                let full = self.anim.is_some() || now >= self.ui.next;
                self.step(now);
                if !full {
                    self.render_live();
                } else if self.ui.state != State::Hidden || self.anim.is_some() {
                    self.render();
                    self.run_commands(); // le dessin peut changer la taille du mini-dock
                }
            }
        }
    }
}

const _: () = assert!(MINI_H < BAR_H);

