//! Notifications des autres applis, Linux : non prises en charge (comme la version C++ : aucun bureau ne permet de
//! les relire). Le réglage l'indique ; une instance d'essai montre quand même une notification inventée.
//! Ouvrir une adresse passe par `xdg-open`.

use crate::feed::{Feed, News};
use crate::gfx::Image;
use std::time::Duration;

#[derive(Clone, Default)]
pub struct Note {
    pub app: String,
    pub title: String,
    pub text: String,
    pub icon: Option<Image>,
    /// identifiant de l'appli, pour la rouvrir au clic ; vide si inconnu
    pub aumid: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
#[allow(dead_code)]
pub enum Status {
    Allowed,
    Denied,
    Unsupported,
}

#[derive(Default)]
pub struct Watch {
    on: bool,
}

impl Watch {
    pub fn set(&mut self, on: bool, feed: &Feed) {
        if on == self.on {
            return;
        }
        self.on = on;
        if on {
            let feed = feed.clone();
            std::thread::spawn(move || {
                if crate::store::trial() {
                    feed.send(News::AppStatus(Status::Allowed));
                    std::thread::sleep(Duration::from_millis(6000));
                    feed.send(News::App(demo_note()));
                } else {
                    feed.send(News::AppStatus(Status::Unsupported));
                }
            });
        }
    }
}

/// Rien à rouvrir : les notes n'ont pas d'identifiant d'appli sous Linux.
pub fn open_app(_: &str) {}

/// Ouvre une adresse ou un fichier avec l'appli prévue par le bureau. Jamais dans une instance d'essai.
pub fn open(target: &str) {
    if crate::store::trial() {
        return;
    }
    let _ = std::process::Command::new("xdg-open")
        .arg(target)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|mut c| std::thread::spawn(move || c.wait()));
}

pub fn demo_note() -> Note {
    Note {
        app: "Messagerie".into(),
        title: "Camille (exemple)".into(),
        text: "On se retrouve à 18 h devant la gare, pense à prendre les billets".into(),
        ..Default::default()
    }
}
