//! Logo d'Aeria, le même que l'appli Android (`ic_aeria.xml`) : l'orbe du dock et son halo, sur carré sombre arrondi.
//! Mêmes nombres dans `tools/logo.py`, qui écrit `assets/aeria.ico`, et dans `installer/linux/aeria.svg`.

type Rgb = [f64; 3];

// Dessin sur 100 × 100, centre en (50, 50).
const CORNER: f64 = 22.5;
const BACK: [Rgb; 2] = [[29.0, 32.0, 48.0], [15.0, 17.0, 25.0]];
const ORB: f64 = 27.0;
/// Rose, violet, bleu, du haut à gauche au bas à droite de l'orbe.
const COLORS: [Rgb; 3] = [[255.0, 143.0, 208.0], [155.0, 107.0, 255.0], [79.0, 211.0, 250.0]];
/// Halo : rayon, début du fondu (part du rayon), opacité.
const HALO: (f64, f64, f64) = (46.0, 0.55, 0.6);
/// Reflet : centre, rayons, opacité en haut (nulle en bas).
const SHINE: (f64, f64, f64, f64, f64) = (45.0, 35.0, 14.0, 8.0, 0.85);

fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// `size` × `size` pixels, en RVBA non prémultiplié.
pub fn rgba(size: i32) -> Vec<u8> {
    let k = size as f64 / 100.0;
    // Part du pixel couverte, d'après sa distance au bord (négative dedans).
    let cover = |d: f64| (0.5 - d * k).clamp(0.0, 1.0);
    let mut px = Vec::with_capacity((size * size * 4) as usize);
    for i in 0..size * size {
        let (x, y) = (((i % size) as f64 + 0.5) / k, ((i / size) as f64 + 0.5) / k);
        let far = (x - 50.0).hypot(y - 50.0);
        let mut c = mix(BACK[0], BACK[1], (x + y) / 200.0);
        c = mix(c, COLORS[1], HALO.2 * ((1.0 - far / HALO.0) / (1.0 - HALO.1)).clamp(0.0, 1.0));
        let t = ((x + y - 100.0 + 2.0 * ORB) / (2.0 * ORB)).clamp(0.0, 2.0);
        let body = if t < 1.0 { mix(COLORS[0], COLORS[1], t) } else { mix(COLORS[1], COLORS[2], t - 1.0) };
        c = mix(c, body, cover(far - ORB));
        let (dx, dy) = (x - SHINE.0, y - SHINE.1);
        let h = (dx / SHINE.2).hypot(dy / SHINE.3);
        let slope = (dx / SHINE.2.powi(2)).hypot(dy / SHINE.3.powi(2)).max(1e-9);
        let fade = SHINE.4 * ((SHINE.3 - dy) / (2.0 * SHINE.3)).clamp(0.0, 1.0);
        c = mix(c, [255.0; 3], cover(h * (h - 1.0) / slope) * fade);
        let q = |v: f64| (v - 50.0).abs() - (50.0 - CORNER);
        let (qx, qy) = (q(x), q(y));
        let edge = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - CORNER;
        px.extend(c.map(|v| v.round() as u8));
        px.push((cover(edge) * 255.0).round() as u8);
    }
    px
}

#[cfg(test)]
mod tests {
    #[test]
    fn meme_dessin_que_l_icone_du_programme() {
        // Image de 64 px du fichier : BMP, lignes de bas en haut, en BVRA.
        let ico = include_bytes!("../assets/aeria.ico");
        let u32_at = |i: usize| u32::from_le_bytes(ico[i..i + 4].try_into().unwrap()) as usize;
        let entry = (0..ico[4] as usize).map(|i| 6 + 16 * i).find(|e| ico[*e] == 64).unwrap();
        let bits = &ico[u32_at(entry + 12) + 40..];
        let want = super::rgba(64);
        for (i, p) in want.chunks(4).enumerate() {
            let at = ((63 - i / 64) * 64 + i % 64) * 4;
            let got = [bits[at + 2], bits[at + 1], bits[at], bits[at + 3]];
            assert!(p.iter().zip(got).all(|(a, b)| a.abs_diff(b) <= 1), "pixel {i} : relancer tools/logo.py");
        }
        // Coins vides, centre plein.
        assert!(want[3] == 0 && want[(32 * 64 + 32) * 4 + 3] == 255);
    }
}
