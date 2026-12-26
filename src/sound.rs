//! Son du toc toc : deux coups sur du bois, calculés ici plutôt que livrés dans un fichier.

use std::f64::consts::TAU;
use std::sync::OnceLock;

const RATE: usize = 44_100;
/// Début de chaque coup (s), et sa force : le second répond, un peu plus fort.
const HITS: [(f64, f64); 2] = [(0.0, 0.85), (0.19, 1.0)];
/// Résonances d'un panneau de bois : fréquence (Hz), force, durée (s).
const WOOD: [(f64, f64, f64); 5] = [(165.0, 0.8, 0.050), (310.0, 1.0, 0.034), (545.0, 0.55, 0.020), (910.0, 0.30, 0.011), (1480.0, 0.14, 0.006)];

/// Fichier WAV (mono, 16 bits).
pub fn knock() -> &'static [u8] {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    WAV.get_or_init(|| wav(&samples()))
}

fn samples() -> Vec<f64> {
    let mut seed = 1u32;
    let mut out = vec![0.0; RATE * 6 / 10];
    for (k, (from, force)) in HITS.into_iter().enumerate() {
        // Le second coup tombe un peu à côté : pas deux fois le même son.
        let tune = 1.0 + 0.035 * k as f64;
        let start = (from * RATE as f64) as usize;
        for (i, s) in out[start..].iter_mut().enumerate() {
            let t = i as f64 / RATE as f64;
            let body: f64 = WOOD.iter().map(|(f, a, d)| a * (TAU * f * tune * t).sin() * (-t / d).exp()).sum();
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let tap = (seed >> 16) as f64 / 32768.0 - 1.0;
            *s += force * (body + 0.35 * tap * (-t / 0.0025).exp()) * (t / 0.0008).min(1.0);
        }
    }
    let top = out.iter().fold(0.0f64, |m, s| m.max(s.abs()));
    out.iter().map(|s| s / top * 0.6).collect()
}

fn wav(s: &[f64]) -> Vec<u8> {
    let n = (s.len() * 2) as u32;
    let mut w = Vec::with_capacity(44 + s.len() * 2);
    w.extend(b"RIFF");
    w.extend((36 + n).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend([1u8, 0, 1, 0]); // PCM, une voie
    w.extend((RATE as u32).to_le_bytes());
    w.extend((RATE as u32 * 2).to_le_bytes());
    w.extend([2u8, 0, 16, 0]);
    w.extend(b"data");
    w.extend(n.to_le_bytes());
    s.iter().for_each(|v| w.extend(((v * 32767.0) as i16).to_le_bytes()));
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deux_coups_nets() {
        let s = samples();
        let peak = |a: f64, b: f64| s[(a * RATE as f64) as usize..(b * RATE as f64) as usize].iter().fold(0.0f64, |m, v| m.max(v.abs()));
        assert!(peak(0.0, 0.05) > 0.4 && peak(0.19, 0.25) > 0.55, "deux coups");
        assert!(peak(0.15, 0.185) < 0.06 && peak(0.5, 0.6) < 0.01, "séparés, puis silence");
        assert!(s.iter().all(|v| v.abs() <= 0.6) && s[0].abs() < 0.01, "ni saturé ni claqué");
        assert_eq!(knock().len(), 44 + s.len() * 2);
        assert_eq!(u32::from_le_bytes(knock()[4..8].try_into().unwrap()) as usize, knock().len() - 8);
        if let Ok(f) = std::env::var("AERIA_KNOCK_WAV") {
            std::fs::write(f, knock()).unwrap();
        }
    }
}
