//! Champ date et heure « jj/mm/aaaa --:-- », saisi partie par partie comme `<input type="datetime-local">`.

use crate::clock::{from_local, local, now_ms};

const MAX: [u32; 5] = [31, 12, 9999, 23, 59];
const EMPTY: [&str; 5] = ["jj", "mm", "aaaa", "--", "--"];
/// séparateur après chaque partie
pub const AFTER: [&str; 5] = ["/", "/", " ", ":", ""];

#[derive(Default)]
pub struct Moment {
    /// jour, mois, année, heure, minute
    part: [Option<u32>; 5],
    pub cur: usize,
    /// chiffres déjà tapés dans la partie courante
    typed: usize,
}

impl Moment {
    /// `None` tant qu'il manque une partie ou si la date n'existe pas.
    pub fn value(&self) -> Option<i64> {
        let [Some(d), Some(mo), Some(y), Some(h), Some(mi)] = self.part else { return None };
        from_local(y as i32, mo, d, h, mi)
    }
    pub fn set(&mut self, ms: i64) {
        let l = local(ms);
        self.part = [l.day, l.month, l.year as u32, l.hour, l.min].map(Some);
        self.typed = 0;
    }
    /// Choisit un jour ; sans heure déjà saisie, prend `hour`.
    pub fn set_day(&mut self, (y, m, d): (i32, u32, u32), hour: u32) {
        (self.part[0], self.part[1], self.part[2]) = (Some(d), Some(m), Some(y as u32));
        self.part[3].get_or_insert(hour);
        self.part[4].get_or_insert(0);
        self.go(3);
    }
    /// Année, mois, jour s'ils sont remplis.
    pub fn day(&self) -> Option<(i32, u32, u32)> {
        Some((self.part[2]? as i32, self.part[1]?, self.part[0]?))
    }
    pub fn text(&self, i: usize) -> String {
        match self.part[i] {
            None => EMPTY[i].into(),
            Some(v) if i == 2 => format!("{v:04}"),
            Some(v) => format!("{v:02}"),
        }
    }

    pub fn go(&mut self, i: usize) {
        self.settle();
        (self.cur, self.typed) = (i.min(4), 0);
    }
    /// Une partie quittée à moitié tapée reste valable : jour et mois commencent à 1.
    fn settle(&mut self) {
        if self.cur < 2 && self.part[self.cur] == Some(0) {
            self.part[self.cur] = Some(1);
        }
    }
    /// Faux s'il n'y a plus de partie de ce côté.
    pub fn shift(&mut self, right: bool) -> bool {
        let to = if right { self.cur + 1 } else { self.cur.wrapping_sub(1) };
        if to > 4 {
            return false;
        }
        self.go(to);
        true
    }

    /// Chiffre, ou séparateur pour passer à la suite.
    pub fn char(&mut self, c: char) {
        let Some(d) = c.to_digit(10) else {
            if matches!(c, '/' | ':' | ' ' | '-' | '.' | 'h') && self.typed > 0 {
                self.shift(true);
            }
            return;
        };
        let (max, len) = (MAX[self.cur], if self.cur == 2 { 4 } else { 2 });
        let old = if self.typed > 0 { self.part[self.cur].unwrap_or(0) } else { 0 };
        let mut v = old * 10 + d;
        if v > max {
            (v, self.typed) = (d, 0);
        }
        self.part[self.cur] = Some(v);
        self.typed += 1;
        if (self.typed == len || (len == 2 && v * 10 > max)) && !self.shift(true) {
            self.typed = 0;
        }
    }

    /// Flèches haut et bas : une partie vide part de l'instant présent.
    pub fn step(&mut self, up: bool) {
        let i = self.cur;
        self.typed = 0;
        let Some(v) = self.part[i] else {
            let l = local(now_ms());
            self.part[i] = Some([l.day, l.month, l.year as u32, l.hour, l.min][i]);
            return;
        };
        let (lo, hi) = ([1, 1, 1970, 0, 0][i], MAX[i]);
        self.part[i] = Some(match up {
            true if v >= hi => lo,
            true => v + 1,
            false if v <= lo => hi,
            false => v - 1,
        });
    }

    pub fn erase(&mut self) {
        (self.part[self.cur], self.typed) = (None, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(s: &str) -> Moment {
        let mut m = Moment::default();
        s.chars().for_each(|c| m.char(c));
        m
    }

    #[test]
    fn saisie_au_clavier() {
        let m = typed("130220271405");
        let l = local(m.value().unwrap());
        assert_eq!((l.day, l.month, l.year, l.hour, l.min), (13, 2, 2027, 14, 5));
        // 4 ne peut pas commencer un jour à deux chiffres : on passe seul au mois.
        assert_eq!(typed("4/3/2027 9:30").value(), typed("040320270930").value());
        assert!(typed("13022027").value().is_none());
        assert!(typed("310220271200").value().is_none(), "31 février");
    }

    #[test]
    fn fleches_et_effacement() {
        let mut m = typed("311220272359");
        m.step(true);
        assert_eq!(m.text(4), "00");
        m.go(1);
        m.step(true);
        assert_eq!(m.text(1), "01");
        m.erase();
        assert!(m.value().is_none() && m.text(1) == "mm");
        assert!(m.shift(false) && !m.shift(false));
    }
}
