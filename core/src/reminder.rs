//! Rappels répétés.

const DAY_MS: i64 = 86_400_000;

/// Prochaine échéance d'un rappel répété après `now`, à la même heure locale. `local` donne, pour une date (ms), les
/// minutes depuis minuit et le jour de la semaine (0 = dimanche) sur cet appareil.
pub fn next(due: i64, repeat: &str, now: i64, local: impl Fn(i64) -> (i64, u32)) -> i64 {
    let want = local(due).0;
    let mut d = due;
    loop {
        d += if repeat == "weekly" { 7 * DAY_MS } else { DAY_MS };
        // Changement d'heure : on revient à l'heure voulue.
        let diff = (want - local(d).0 + 720).rem_euclid(1440) - 720;
        d += diff * 60_000;
        if d > now && !(repeat == "weekdays" && matches!(local(d).1, 0 | 6)) {
            return d;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i64 = 3_600_000;

    /// Paris autour du passage à l'heure d'hiver du dimanche 25/10/2026, 3 h → 2 h (1 h UTC).
    fn paris(t: i64) -> (i64, u32) {
        let t = t + if t < 1_792_890_000_000 { 2 * H } else { H };
        (t.rem_euclid(DAY_MS) / 60_000, ((t.div_euclid(DAY_MS) + 4) % 7) as u32)
    }

    #[test]
    fn meme_heure_apres_le_changement() {
        let friday = 1_792_738_800_000; // vendredi 23/10/2026, 9 h
        assert_eq!(paris(friday), (540, 5));
        assert_eq!(next(friday, "daily", friday, paris), friday + DAY_MS);
        let monday = friday + 3 * DAY_MS + H; // une heure de plus : l'heure a changé
        assert_eq!(next(friday, "weekdays", friday, paris), monday);
        assert_eq!(paris(monday), (540, 1));
        assert_eq!(next(friday, "weekly", friday, paris), friday + 7 * DAY_MS + H);
        assert_eq!(next(friday, "daily", friday + 10 * DAY_MS, paris), friday + 10 * DAY_MS + H, "jours manqués sautés");
    }
}
