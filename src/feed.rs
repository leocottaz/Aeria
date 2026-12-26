//! Nouvelles des fils de fond (lecture en cours, paroles, notifications) : rangées dans une file que la boucle du
//! dock vide après avoir été réveillée. L'interface n'est jamais touchée hors de son fil.

use crate::appnotifs::{Note, Status};
use crate::chat::attach::Attachment;
use crate::chat::{Shot, Wire};
use crate::lyrics::Lyrics;
use crate::media::{Art, Track};
use serde_json::Value;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
#[cfg(windows)]
use std::time::{Duration, Instant};
#[cfg(windows)]
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
#[cfg(windows)]
use windows_core::Interface;
#[cfg(windows)]
use windows_future::{AsyncStatus, IAsyncOperation};

pub enum News {
    /// morceau suivi ; la pochette n'est jointe que lorsqu'elle change (`Some(None)` = il n'y en a pas)
    Track(Option<Track>, Option<Option<Box<Art>>>),
    /// paroles du morceau dont voici la clé
    Lyrics(String, Lyrics),
    App(Note),
    AppStatus(Status),
    /// réponse de Claude ou d'un autre service, au fil de l'eau
    Wire(u64, Wire),
    /// fichiers trouvés par l'outil de recherche
    Found(u64, Result<Vec<Value>, String>),
    Shot(u64, Result<Shot, String>),
    /// Claude Code est-il installé, et dans quelle version
    Claude(bool, String),
    /// pièces jointes lues
    Files(Vec<Result<Attachment, String>>),
    /// fichier choisi pour une étape d'un mode
    Picked(String),
    /// photo de profil choisie, prête à servir
    Photo(Result<String, String>),
    /// des fichiers survolent le dock (vrai) ou s'en vont (faux)
    Dropping(bool),
    /// où ils en sont (px, dans la fenêtre du dock)
    DragAt(i32, i32),
    /// fichiers déposés, et où
    Dropped(Vec<std::path::PathBuf>, (i32, i32)),
    /// fichiers gardés sur l'étagère
    Kept(Vec<serde_json::Map<String, Value>>),
    /// une appli surveillée vient de s'ouvrir
    AppStarted(String),
    /// état de la commande vocale
    Voice(crate::voice::Msg),
    /// l'encoche « j'écoute » s'ouvre (vrai) ou se ferme
    Listening(bool),
    /// fin du téléchargement d'un modèle vocal (erreur éventuelle)
    VoiceDownloaded(Option<String>),
    /// releases publiées (`None` : GitHub injoignable)
    Releases(Option<Vec<crate::updater::Release>>),
    /// avancement d'une mise à jour
    Update(crate::updater::Step),
    /// « Dis-le, c'est écrit » : avancement de la consigne donnée
    Write(u64, crate::write::Step),
    /// synchro avec les autres appareils
    Sync(crate::relay::Event),
}

/// Réveille la boucle du dock depuis n'importe quel fil.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
pub struct Feed {
    tx: Sender<News>,
    wake: Waker,
}

impl Feed {
    pub fn new(wake: Waker) -> (Feed, Receiver<News>) {
        let (tx, rx) = channel();
        (Feed { tx, wake }, rx)
    }
    pub fn send(&self, n: News) {
        if self.tx.send(n).is_ok() {
            (self.wake)();
        }
    }
}

#[cfg(windows)]
/// Attend une opération de Windows, `ms` au plus. Réservé aux fils de fond.
pub fn wait<T: windows_core::RuntimeType + 'static>(op: windows_core::Result<IAsyncOperation<T>>, ms: u64) -> Option<T> {
    let op = op.ok()?;
    let end = Instant::now() + Duration::from_millis(ms);
    while op.Status().ok()? == AsyncStatus::Started {
        if Instant::now() > end {
            let _ = op.Cancel();
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    op.GetResults().ok()
}

#[cfg(windows)]
/// Contenu d'un flux de Windows (pochette, logo), `max` octets au plus.
pub fn bytes(r: &IRandomAccessStreamReference, max: u64) -> Option<Vec<u8>> {
    let stream = wait(r.OpenReadAsync(), 4000)?;
    let size = stream.Size().ok().filter(|n| (1..=max).contains(n))? as u32;
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let op = reader.LoadAsync(size).and_then(|op| op.cast::<IAsyncOperation<u32>>());
    let mut out = vec![0; wait(op, 4000)? as usize];
    reader.ReadBytes(&mut out).ok()?;
    (!out.is_empty()).then_some(out)
}
