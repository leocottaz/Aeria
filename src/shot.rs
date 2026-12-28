//! Captures hors écran, pour vérifier le rendu (`tools/shot.py`, option `shot` de Cargo).
//! Chaque image est écrite en BGRA prémultiplié : `<nom>_<largeur>x<hauteur>.raw`.

use crate::gfx::{Canvas, Surface};
use crate::ui::{Act, State, Tab, Ui, BAR_H, INSET};
use crate::model::Rec;
use crate::{appnotifs, lyrics, media, model::Model, store::Store};
use std::time::Instant;

const SCALE: f32 = 1.25;

/// Film des nouveautés, image par image (1280 × 720, BGRA) sur la sortie standard, pour en faire une vidéo :
/// `AERIA_FILM_RAW=1 aeria <dossier> | ffmpeg -f rawvideo -pix_fmt bgra -s 1280x720 -r 30 -i - -pix_fmt yuv420p film.mp4`.
fn film_raw(ui: &mut Ui) {
    use std::io::Write;
    let (w, h) = (1280, 720);
    let mut out = std::io::stdout().lock();
    let mut cv = Canvas::new(1.0).expect("Direct2D");
    let s = Surface::new(w, h).expect("bitmap");
    let r = crate::gfx::Rect::new(0.0, 0.0, w as f32, h as f32);
    ui.film_demo(0.0);
    let secs = ui.film_left() / 1000.0 - 3.0;
    for i in 0..=(secs * 30.0) as usize {
        ui.film_seek(i as f64 / 30.0);
        cv.begin(&s, &crate::gfx::Px { left: 0, top: 0, right: w, bottom: h }).expect("begin");
        ui.film_frame(&mut cv, &r);
        cv.end().expect("end");
        out.write_all(s.pixels()).expect("écriture");
    }
}

pub fn run(dir: &str) {
    std::fs::create_dir_all(dir).expect("dossier de sortie");
    let mut ui = Ui::new(Model::load(Store::open()));
    if std::env::var("AERIA_FILM_RAW").is_ok() {
        return film_raw(&mut ui);
    }
    let panel_h = ui.m.settings.panel_h;
    let mut cv = Canvas::new(SCALE).expect("Direct2D");
    ui.tick(0.0);
    ui.measure_mini(&mut cv);
    let first = ui.m.notes_by_recent().first().map(|&i| ui.m.notes[i]["id"].as_str().unwrap_or("").to_string());
    let note = |a: Act| if first.is_some() { vec![a] } else { vec![] };
    let folder: Vec<Act> = ui.m.folders_sorted().first().map(|&i| ui.m.folders[i]["id"].as_str().unwrap_or("").to_string())
        .map(|f| vec![Act::NoteBack, Act::FolderOpen(f)]).unwrap_or_default();
    let rem: Vec<Act> = ui.m.upcoming().first().map(|&i| vec![Act::RemEdit(ui.m.reminders[i].s("id").to_string())]).unwrap_or_default();
    let shots = [
        ("bar", State::Bar, Tab::Today, vec![]),
        ("today", State::Panel, Tab::Today, vec![]),
        ("todo", State::Panel, Tab::Todo, vec![]),
        ("reminders", State::Panel, Tab::Reminders, vec![]),
        ("reminders-edit", State::Panel, Tab::Reminders, rem),
        ("timer", State::Panel, Tab::Timer, vec![]),
        ("set-look", State::Panel, Tab::Settings, vec![Ui::page("appearance")]),
        ("set-open", State::Panel, Tab::Settings, vec![Ui::page("behavior")]),
        ("set-notifs", State::Panel, Tab::Settings, vec![Ui::page("notifications")]),
        ("set-system", State::Panel, Tab::Settings, vec![Ui::page("system")]),
        ("notes", State::Panel, Tab::Notes, vec![]),
        ("note", State::Panel, Tab::Notes, note(Act::NoteOpen(first.clone().unwrap_or_default()))),
        ("note-themes", State::Panel, Tab::Notes, note(Act::NoteThemes)),
        ("note-folders", State::Panel, Tab::Notes, note(Act::NoteFolders)),
        ("notes-folder", State::Panel, Tab::Notes, folder),
        ("folder-new", State::Panel, Tab::Notes, vec![Act::FolderBack, Act::FolderNew]),
        ("set-music", State::Panel, Tab::Settings, vec![Ui::page("music")]),
        ("chat", State::Panel, Tab::Chat, vec![]),
        ("set-aeria", State::Panel, Tab::Settings, vec![Ui::page("aeria")]),
        ("set-aeria-api", State::Panel, Tab::Settings, vec![Ui::page("aeria"), Act::Set("backend", "api")]),
        ("set-aeria-free", State::Panel, Tab::Settings, vec![Ui::page("aeria"), Act::Set("category", "free"), Act::Adv(1)]),
        ("set-modes", State::Panel, Tab::Settings, vec![Ui::page("modes")]),
        ("set-mode", State::Panel, Tab::Settings, vec![]),
        ("set-mode-step", State::Panel, Tab::Settings, vec![]),
        ("set-mode-menu", State::Panel, Tab::Settings, vec![]),
        ("set-mode-end", State::Panel, Tab::Settings, vec![]),
        ("set-mode-new", State::Panel, Tab::Settings, vec![]),
        ("set-voice", State::Panel, Tab::Settings, vec![Ui::page("voice")]),
        ("set-voice-haiku", State::Panel, Tab::Settings, vec![Ui::page("voice"), Act::Set("voiceWriteBy", "claude"), Act::Set("voiceWriteKey", "altgr")]),
        ("set-voice-win", State::Panel, Tab::Settings, vec![Ui::page("voice"), Act::Set("voiceEngine", "groq")]),
        ("upd-banner", State::Panel, Tab::Settings, vec![Ui::page("system")]),
        ("upd-busy", State::Panel, Tab::Today, vec![]),
        ("upd-notes", State::Panel, Tab::Today, vec![]),
        ("film-1.5", State::Panel, Tab::Today, vec![]),
        ("film-5.9", State::Panel, Tab::Today, vec![]),
        ("film-8.0", State::Panel, Tab::Today, vec![]),
        ("film-10.9", State::Panel, Tab::Today, vec![]),
        ("film-14.4", State::Panel, Tab::Today, vec![]),
        ("film-18.2", State::Panel, Tab::Today, vec![]),
        ("film-21.6", State::Panel, Tab::Today, vec![]),
        ("film-25.0", State::Panel, Tab::Today, vec![]),
        ("film-29.4", State::Panel, Tab::Today, vec![]),
        ("film-35.5", State::Panel, Tab::Today, vec![]),
        ("film-text", State::Panel, Tab::Today, vec![Act::FilmText]),
        ("film-small", State::Panel, Tab::Today, vec![]),
        ("film-light", State::Panel, Tab::Today, vec![]),
        ("phone-0", State::Panel, Tab::Today, vec![]),
        ("phone-1", State::Panel, Tab::Today, vec![]),
        ("phone-2", State::Panel, Tab::Today, vec![]),
        ("phone-3", State::Panel, Tab::Today, vec![]),
        ("set-devices", State::Panel, Tab::Settings, vec![Act::PhoneClose, Ui::page("devices")]),
        ("set-devices-on", State::Panel, Tab::Settings, vec![Ui::page("devices")]),
        ("set-devices-password", State::Panel, Tab::Settings, vec![Ui::page("devices")]),
        ("set-devices-sure", State::Panel, Tab::Settings, vec![]),
        ("listen", State::Listen, Tab::Today, vec![]),
        ("listen-said", State::Listen, Tab::Today, vec![]),
        ("listen-answer", State::Listen, Tab::Today, vec![]),
        ("mini", State::Mini, Tab::Today, vec![]),
        ("peek", State::Peek, Tab::Today, vec![]),
        ("progress", State::Progress, Tab::Today, vec![]),
    ];
    // `AERIA_SHOTS=nom,nom` : seulement ces captures.
    let only = std::env::var("AERIA_SHOTS").unwrap_or_default();
    if only.is_empty() {
        film_cost(&mut ui, &mut cv);
    }
    let w = (ui.full_w() * SCALE).round() as i32;
    let h = ((INSET + BAR_H + panel_h + 10.0) * SCALE).round() as i32;
    let s = Surface::new(w, h).expect("bitmap");
    let mut now = 100_000.0;
    let width = ui.m.settings.width;
    let mut saved = None;
    // Les mêmes écrans avec une musique, des paroles et une notification inventées.
    let playing = [
        ("np-bar", State::Bar, Tab::Today, vec![]),
        ("np-card", State::Music, Tab::Today, vec![]),
        ("np-today", State::Panel, Tab::Today, vec![]),
        ("np-music", State::Panel, Tab::Music, vec![]),
        ("np-alone", State::Panel, Tab::Music, vec![Act::LyricsOpen]),
        ("np-loading", State::Panel, Tab::Music, vec![Act::LyricsOpen]),
        ("np-missing", State::Panel, Tab::Music, vec![]),
        ("np-look", State::Panel, Tab::Settings, vec![Ui::page("appearance")]),
        ("np-modes", State::Panel, Tab::Settings, vec![Ui::page("modes")]),
        ("np-modes-hover", State::Panel, Tab::Settings, vec![]),
        ("np-mini", State::Mini, Tab::Today, vec![]),
        ("np-note", State::Mini, Tab::Today, vec![]),
        ("alert", State::Mini, Tab::Today, vec![]),
        ("alert-long", State::Mini, Tab::Today, vec![]),
        ("alert-timer", State::Mini, Tab::Today, vec![]),
        ("alert-none", State::Mini, Tab::Today, vec![]),
        ("copy-date", State::Mini, Tab::Today, vec![]),
        ("copy-link", State::Mini, Tab::Today, vec![]),
        ("copy-text", State::Mini, Tab::Today, vec![]),
        ("copy-done", State::Mini, Tab::Today, vec![]),
        ("copy-phone", State::Mini, Tab::Today, vec![]),
        ("copy-address", State::Mini, Tab::Today, vec![]),
        ("copy-calc", State::Mini, Tab::Today, vec![]),
        ("low-20", State::Mini, Tab::Today, vec![]),
        ("low-10", State::Mini, Tab::Today, vec![]),
        ("low-none", State::Mini, Tab::Today, vec![]),
        ("phone-note", State::Mini, Tab::Today, vec![]),
        ("phone-masked", State::Mini, Tab::Today, vec![]),
        ("phone-code", State::Mini, Tab::Today, vec![]),
        ("phone-code-hidden", State::Mini, Tab::Today, vec![]),
        ("phone-code-done", State::Mini, Tab::Today, vec![]),
        ("phone-none", State::Mini, Tab::Today, vec![]),
        ("set-notifs-phone", State::Panel, Tab::Settings, vec![Ui::page("notifications")]),
        ("write-hear", State::Mini, Tab::Today, vec![]),
        ("write-work", State::Mini, Tab::Today, vec![]),
        ("write-done", State::Mini, Tab::Today, vec![]),
        ("write-ready", State::Mini, Tab::Today, vec![]),
        ("write-fail", State::Mini, Tab::Today, vec![]),
        ("write-none", State::Mini, Tab::Today, vec![]),
        ("set-notifs-copy", State::Panel, Tab::Settings, vec![Ui::page("notifications")]),
        ("shelf", State::Panel, Tab::Shelf, vec![]),
        ("shelf-today", State::Panel, Tab::Today, vec![]),
        ("shelf-drop", State::Panel, Tab::Today, vec![]),
        ("shelf-drop-phone", State::Panel, Tab::Today, vec![]),
        ("shelf-drop-narrow", State::Panel, Tab::Today, vec![]),
        ("shelf-mini", State::Mini, Tab::Today, vec![]),
        ("shelf-empty", State::Panel, Tab::Shelf, vec![]),
        ("friends-new", State::Panel, Tab::Settings, vec![Ui::page("devices")]),
        ("friends-page", State::Panel, Tab::Settings, vec![Ui::page("devices")]),
        ("friends-narrow", State::Panel, Tab::Settings, vec![Ui::page("devices")]),
        ("friends-today", State::Panel, Tab::Today, vec![]),
        ("friends-knock-today", State::Panel, Tab::Today, vec![]),
        ("friends-wait", State::Panel, Tab::Today, vec![]),
        ("friends-answered", State::Panel, Tab::Today, vec![]),
        ("friends-soon", State::Panel, Tab::Today, vec![]),
        ("friends-files-today", State::Panel, Tab::Today, vec![]),
        ("friends-files", State::Panel, Tab::Settings, vec![Ui::page("devices")]),
        ("friends-drop", State::Panel, Tab::Today, vec![]),
        ("friends-light", State::Panel, Tab::Settings, vec![Act::Dark(false), Ui::page("devices")]),
        ("friends-knock", State::Mini, Tab::Today, vec![Act::Dark(true)]),
        ("friends-offer", State::Mini, Tab::Today, vec![]),
        ("friends-photo-knock", State::Mini, Tab::Today, vec![]),
        ("friends-photo-page", State::Panel, Tab::Settings, vec![Ui::page("devices")]),
        ("friends-ask", State::Mini, Tab::Today, vec![]),
        ("friends-answer", State::Mini, Tab::Today, vec![]),
    ];
    let silent = ("music-none", State::Panel, Tab::Music, vec![]);
    for (name, state, tab, acts) in shots.into_iter().chain([silent]).chain(playing) {
        if !only.is_empty() && !only.split(',').any(|o| o == name) {
            continue;
        }
        match name {
            "np-bar" => {
                let t = media::demo_track(1);
                ui.got_track(Some(t.clone()), Some(Some(Box::new(media::demo_art(0)))), now);
                ui.got_lyrics(&t.key(), lyrics::demo());
            }
            "set-aeria" => ui.chat_news(now, |c, _| c.claude_found(true, "2.4.1 (Claude Code)".into())),
            "set-voice" => ui.voice_news(now, crate::voice::Msg { state: "downloading", pct: Some(42), model: "small", ..Default::default() }),
            "set-mode" | "set-mode-step" | "set-mode-menu" | "set-mode-end" | "set-mode-new" | "np-modes-hover" => ui.mode_demo(name),
            "upd-banner" => ui.update_demo(None, false),
            "upd-busy" => ui.update_demo(Some(crate::updater::Step::Downloading(42)), false),
            "upd-notes" => ui.update_demo(None, true),
            "film-small" => {
                ui.m.set("width", 480);
                ui.m.set("panelH", 320);
                ui.film_demo(18.2);
            }
            "film-light" => {
                ui.m.set("width", width);
                ui.m.set("panelH", panel_h);
                ui.act(Act::Dark(false));
                ui.film_demo(4.9);
            }
            n if n.starts_with("film-") => ui.film_demo(n[5..].parse().unwrap_or(0.0)),
            "phone-0" | "phone-1" | "phone-2" | "phone-3" => {
                ui.update_demo(None, false);
                ui.act(Act::WhatsNewClose);
                ui.act(Act::UpdLater);
                ui.phone_demo(name.as_bytes()[6] as usize - b'0' as usize);
            }
            "set-devices-on" => ui.devices_demo(false),
            "set-devices-password" => {
                ui.password_demo();
                ui.wheel(-3.0);
            }
            "set-devices-sure" => {
                ui.devices_demo(true);
                ui.wheel(-3.0);
            }
            "listen" => {
                ui.pill_reset();
                ui.voice_news(now, crate::voice::Msg { state: "awake", ..Default::default() });
            }
            "listen-said" => {
                ui.voice_news(now, crate::voice::Msg { state: "partial", text: "Mets un minuteur de dix minutes pour les pâtes".into(), ..Default::default() })
            }
            "listen-answer" => ui.pill_demo("Quelle heure est-il ?", "Il est **17 h 46**. Tu as encore un rappel à 18 h : *appeler Camille*."),
            "np-loading" => ui.got_lyrics(&media::demo_track(1).key(), lyrics::Lyrics::Loading),
            "np-missing" => ui.got_lyrics(&media::demo_track(1).key(), lyrics::Lyrics::Missing),
            "np-mini" => ui.got_lyrics(&media::demo_track(1).key(), lyrics::demo()),
            "np-note" => {
                ui.m.set("appNotifs", true);
                ui.set_state(State::Mini, now);
                ui.got_note(appnotifs::demo_note(), now);
            }
            // Alertes inventées, pendant la lecture : elles passent devant les paroles.
            "alert" | "alert-long" => {
                ui.drop_notice();
                let wall = crate::clock::now_ms();
                let text = if name == "alert" { "Appeler Camille" } else { "Envoyer le dossier d'inscription avant la fermeture du bureau" };
                let r = serde_json::json!({"id": name, "text": text, "due": wall, "repeat": "none", "firedAt": wall, "done": false});
                saved.get_or_insert_with(|| std::mem::take(&mut ui.m.reminders));
                ui.m.reminders.extend(r.as_object().cloned());
            }
            "phone-note" | "phone-masked" | "phone-code" | "phone-code-hidden" | "phone-code-done" | "phone-none" => ui.phone_note_demo(name, now),
            "low-20" => ui.low_demo(20, now),
            "low-10" => ui.low_demo(10, now),
            "low-none" => ui.low_demo(0, now),
            "alert-timer" => {
                ui.m.timer_countdown(1000);
                ui.m.check(crate::clock::now_ms() + 2000);
            }
            "alert-none" => {
                ui.m.timer_reset();
                ui.m.reminders = saved.take().unwrap_or_default();
            }
            "copy-date" | "copy-link" | "copy-text" | "copy-done" | "copy-phone" | "copy-address" | "copy-calc" => ui.offer_demo(name, now),
            "write-hear" | "write-work" | "write-done" | "write-ready" | "write-fail" | "write-none" => ui.write_demo(name, now),
            "shelf" => ui.shelf_demo(),
            "shelf-drop" => {
                ui.set_state(state, now);
                ui.set_dropping(true, now);
            }
            "shelf-drop-phone" => ui.devices_demo(false),
            "shelf-drop-narrow" => ui.m.set("width", 480),
            "shelf-mini" => {
                ui.m.set("width", width);
                ui.set_dropping(false, now);
            }
            "shelf-empty" => ui.m.shelf.clear(),
            "friends-new" | "friends-page" => ui.friends_demo(name, now),
            "friends-narrow" => ui.m.set("width", 480),
            "friends-today" => {
                ui.m.set("width", width);
                ui.friends_demo("friends-page", now);
            }
            "friends-knock-today" => ui.friends_demo("friends-knock", now),
            "friends-soon" => ui.friends_demo("friends-answer", now),
            "friends-answered" | "friends-wait" => ui.friends_demo(name, now),
            "friends-files-today" => ui.friends_demo("friends-files", now),
            "friends-drop" => ui.set_dropping(true, now),
            "friends-files" => ui.set_dropping(false, now),
            "friends-light" => ui.friends_demo("friends-page", now),
            "friends-photo-page" => {
                ui.set_dropping(false, now);
                ui.friends_demo("friends-photos", now);
            }
            "friends-photo-knock" => {
                ui.set_state(State::Mini, now);
                ui.friends_demo("friends-photos", now);
            }
            "friends-knock" | "friends-offer" | "friends-ask" | "friends-answer" => {
                ui.set_state(State::Mini, now);
                ui.friends_demo(name, now);
            }
            _ => {}
        }
        ui.measure_mini(&mut cv);
        ui.measure_card(&mut cv);
        ui.open_tab(tab);
        ui.set_state(state, now);
        acts.into_iter().for_each(|a| ui.act(a));
        // Plusieurs images, pour que les transitions arrivent au bout ; la dernière est chronométrée.
        let mut ms = 0.0;
        for i in 0..12 {
            // La hauteur de la page n'est connue qu'une fois le dock ouvert.
            if i >= 6 && name == "set-notifs-copy" {
                ui.wheel(-30.0);
            }
            if let Some(at) = name.strip_prefix("film-").and_then(|n| n.parse().ok()) {
                ui.film_seek(at); // l'image demandée, une fois la carte en place
            }
            let t = Instant::now();
            cv.begin(&s, &crate::gfx::Px { left: 0, top: 0, right: w, bottom: h }).expect("begin");
            ui.draw(&mut cv, 0.0, 0.0, now);
            cv.end().expect("end");
            ms = t.elapsed().as_secs_f64() * 1000.0;
            now += 150.0;
        }
        if name == "film-light" {
            ui.act(Act::Dark(true));
        }
        std::fs::write(format!("{dir}/{name}_{}x{h}.raw", s.w), s.pixels()).expect("écriture");
        println!("{name} : {ms:.1} ms par image");
    }
}

/// Coût d'une image du film des nouveautés redessinée seule, sur toute sa durée, dans un grand dock.
fn film_cost(ui: &mut Ui, cv: &mut Canvas) {
    let (width, panel_h) = (ui.m.settings.width, ui.m.settings.panel_h);
    ui.m.set("width", 960);
    ui.m.set("panelH", 760);
    let (w, h) = ((ui.full_w() * SCALE) as i32, ((INSET + BAR_H + 770.0) * SCALE) as i32);
    let s = Surface::new(w, h).expect("bitmap");
    let all = crate::gfx::Px { left: 0, top: 0, right: w, bottom: h };
    ui.set_state(State::Panel, 0.0);
    ui.film_demo(0.0);
    let mut now = 1000.0;
    for _ in 0..12 {
        cv.begin(&s, &all).expect("begin");
        ui.draw(cv, 0.0, 0.0, now);
        cv.end().expect("end");
        now += 150.0;
    }
    let mut times = vec![];
    for i in 0..300 {
        let Some(r) = ui.live_areas()[2] else { break };
        ui.film_seek(i as f64 * 0.1);
        let zone = crate::gfx::Px { left: (r.x * SCALE) as i32, top: (r.y * SCALE) as i32, right: (r.right() * SCALE).ceil() as i32, bottom: (r.bottom() * SCALE).ceil() as i32 };
        let t = Instant::now();
        cv.begin(&s, &zone).expect("begin");
        ui.draw_live(cv, 2, 0.0, 0.0, now);
        cv.end().expect("end");
        times.push(t.elapsed().as_secs_f64() * 1000.0);
        now += 33.0;
    }
    for (i, ms) in times.iter().enumerate().filter(|t| *t.1 > 33.0) {
        println!("film seul, à {:.1} s : {ms:.0} ms", i as f64 * 0.1);
    }
    times.sort_by(f64::total_cmp);
    if let (Some(max), n) = (times.last(), times.len()) {
        println!("film seul ({w}x{h}) : médiane {:.1} ms, 95 % {:.1} ms, max {max:.1} ms", times[n / 2], times[n * 95 / 100]);
    }
    ui.act(Act::WhatsNewClose);
    ui.m.set("width", width);
    ui.m.set("panelH", panel_h);
}
