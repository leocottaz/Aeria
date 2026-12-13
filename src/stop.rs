//! Arrêt d'un travail de fond (requête, Claude Code) depuis le fil de l'interface.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

#[derive(Default)]
pub struct Stop {
    asked: AtomicBool,
    /// comment interrompre ce qui est en cours : fermer la connexion, tuer le processus
    how: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Stop {
    pub fn asked(&self) -> bool {
        self.asked.load(Ordering::SeqCst)
    }
    pub fn now(&self) {
        self.asked.store(true, Ordering::SeqCst);
        let how = self.how.lock().ok().and_then(|mut h| h.take());
        if let Some(f) = how {
            f();
        }
    }
    /// Donne le moyen d'interrompre ; appliqué aussitôt si l'arrêt est déjà demandé.
    pub fn arm(&self, f: impl FnOnce() + Send + 'static) {
        if let Ok(mut h) = self.how.lock() {
            *h = Some(Box::new(f));
        }
        if self.asked() {
            self.now();
        }
    }
    /// Le travail est fini. Faux si l'arrêt a déjà servi (la poignée est alors fermée).
    pub fn disarm(&self) -> bool {
        self.how.lock().ok().and_then(|mut h| h.take()).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn un_seul_arret() {
        let n = Arc::new(AtomicBool::new(false));
        let s = Stop::default();
        let m = n.clone();
        s.now(); // demandé avant même que le travail commence
        s.arm(move || m.store(true, Ordering::SeqCst));
        assert!(n.load(Ordering::SeqCst) && !s.disarm());
        let t = Stop::default();
        t.arm(|| unreachable!());
        assert!(t.disarm());
        t.now();
    }
}
