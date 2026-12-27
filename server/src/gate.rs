//! Places comptées : tant par client, tant en tout. Une place se libère quand on la lâche.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

pub struct Gate {
    max_one: usize,
    max_all: usize,
    /// total, et part de chacun
    used: Mutex<(usize, HashMap<String, usize>)>,
}

/// Places prises.
pub struct Held {
    gate: Arc<Gate>,
    who: String,
    n: usize,
}

impl Gate {
    pub fn new(max_one: usize, max_all: usize) -> Arc<Gate> {
        Arc::new(Gate { max_one, max_all, used: Mutex::default() })
    }

    fn lock(&self) -> MutexGuard<'_, (usize, HashMap<String, usize>)> {
        self.used.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Prend `n` places pour `who` ; `None` s'il n'y en a plus assez.
    pub fn take(self: &Arc<Self>, who: &str, n: usize) -> Option<Held> {
        let mut u = self.lock();
        let mine = u.1.get(who).copied().unwrap_or(0) + n;
        if mine > self.max_one || u.0 + n > self.max_all {
            return None;
        }
        u.0 += n;
        if n > 0 {
            u.1.insert(who.into(), mine);
        }
        Some(Held { gate: self.clone(), who: who.into(), n })
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let mut u = self.gate.lock();
        u.0 -= self.n;
        if let Some(m) = u.1.get_mut(&self.who) {
            *m -= self.n;
            if *m == 0 {
                u.1.remove(&self.who);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_rendues() {
        let g = Gate::new(2, 3);
        let a = (g.take("a", 1).unwrap(), g.take("a", 1).unwrap());
        assert!(g.take("a", 1).is_none(), "sa part est prise");
        let b = g.take("b", 1).unwrap();
        assert!(g.take("c", 1).is_none(), "plus rien pour personne");
        assert!(g.take("c", 0).is_some());
        drop((a, b));
        assert!(g.take("c", 2).is_some());
        let u = g.lock();
        assert_eq!((u.0, u.1.len()), (0, 0));
    }
}
