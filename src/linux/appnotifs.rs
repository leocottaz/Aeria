//! Linux : aucun bureau ne permet de relire les notifications des autres applis, le réglage l'indique. Ouvrir une
//! adresse passe par `xdg-open`. Voir `appnotifs.rs`.

use super::Status;
use crate::feed::{Feed, News};

pub fn run(feed: &Feed, _live: &dyn Fn() -> bool) {
    feed.send(News::AppStatus(Status::Unsupported));
}

/// Rien à rouvrir : les notes n'ont pas d'identifiant d'appli sous Linux.
pub fn open_app(_: &str) {}

pub fn open(target: &str) {
    let _ = std::process::Command::new("xdg-open")
        .arg(target)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|mut c| std::thread::spawn(move || c.wait()));
}
