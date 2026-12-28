//! Notifications des autres applis (Discord, mails…), montrées dans la pastille du dock rangé, et ouverture d'une
//! adresse. Éteint par défaut : rien n'est lu tant que le réglage est coupé. Lecture : `windows/appnotifs.rs` ;
//! `linux/appnotifs.rs` ne sait qu'ouvrir.

use crate::feed::{Feed, News};
use crate::gfx::Image;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[cfg(windows)]
#[path = "windows/appnotifs.rs"]
mod sys;
#[cfg(not(windows))]
#[path = "linux/appnotifs.rs"]
mod sys;
pub use sys::open_app;

#[derive(Clone, Default)]
pub struct Note {
    pub app: String,
    pub title: String,
    pub text: String,
    pub icon: Option<Image>,
    /// identifiant de l'appli, pour la rouvrir au clic ; vide si inconnu
    pub aumid: String,
    /// notification du téléphone : son identifiant là-bas ; vide si elle vient de ce PC
    pub phone: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Status {
    Allowed,
    Denied,
    Unsupported,
}

#[derive(Default)]
pub struct Watch {
    /// change à chaque démarrage ou arrêt : l'ancien fil s'arrête
    turn: Arc<AtomicU64>,
    on: bool,
}

impl Watch {
    pub fn set(&mut self, on: bool, feed: &Feed) {
        if on == self.on {
            return;
        }
        self.on = on;
        let mine = self.turn.fetch_add(1, Ordering::Relaxed) + 1;
        if on {
            let (turn, feed) = (self.turn.clone(), feed.clone());
            std::thread::spawn(move || {
                let live = || turn.load(Ordering::Relaxed) == mine;
                if crate::store::trial() { demo(&feed) } else { sys::run(&feed, &live) }
            });
        }
    }
}

/// Ouvre une adresse ou un fichier avec l'appli prévue par le système. Jamais dans une instance d'essai.
pub fn open(target: &str) {
    if !crate::store::trial() {
        sys::open(target);
    }
}

/// Instance d'essai : une notification inventée, aucune vraie n'est lue.
fn demo(feed: &Feed) {
    feed.send(News::AppStatus(Status::Allowed));
    std::thread::sleep(Duration::from_millis(6000));
    feed.send(News::App(demo_note()));
}

pub fn demo_note() -> Note {
    Note {
        app: "Messagerie".into(),
        title: "Camille (exemple)".into(),
        text: "On se retrouve à 18 h devant la gare, pense à prendre les billets".into(),
        ..Default::default()
    }
}
