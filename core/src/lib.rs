//! Règles d'Aeria écrites une seule fois : le dock (Windows, Linux), le relais (`server/`) et le téléphone
//! (`android/bridge/`) les partagent. Ni écran, ni réseau, ni appel au système ici.

pub mod account;
pub mod code;
pub mod files;
pub mod note;
pub mod reminder;
pub mod sha256;
#[cfg(feature = "sync")]
pub mod sync;
