//! Style commun au dock et à l'appli Android : rayons, textes, halo rose.
//! Les couleurs viennent de `Theme` et de `ACCENTS`.
//!
//! L'appli Android (`android/`) ne recopie rien à la main : ses ressources
//! `aeria_tokens.xml` sont produites à partir d'ici. Après un changement de style :
//! `AERIA_WRITE_ANDROID=1 cargo test ressources_android`. Sans cela, ce test échoue.

use crate::gfx::{display, text, Color, Style};

/// Coins bas du verre du dock (et coins du panneau Android).
pub const SHELL_RADIUS: f32 = 18.0;
/// Champs de saisie.
pub const FIELD_RADIUS: f32 = 10.0;
/// Bulle de l'utilisateur dans le chat : coins, et coin bas droit pincé.
pub const BUBBLE_RADIUS: f32 = 17.0;
pub const BUBBLE_TAIL: f32 = 5.0;
/// Orbe : formes successives (`border-radius` en %, 4 horizontaux puis 4 verticaux,
/// dans l'ordre haut gauche, haut droit, bas droit, bas gauche).
pub const ORB_MORPH: [[f32; 8]; 3] = [
    [42., 58., 55., 45., 48., 42., 58., 52.],
    [58., 42., 46., 54., 55., 58., 42., 45.],
    [48., 52., 60., 40., 42., 50., 50., 58.],
];
/// Orbe au repos : durée d'un cycle de formes, puis d'un tour (ms).
pub const ORB_IDLE: (f64, f64) = (9000.0, 7000.0);
/// Troisième halo du verre, sous le panneau.
pub const HALO_PINK: Color = Color::hex(0xff7ad9);
/// Titre et sous-titre d'une vue.
pub const TITLE_STYLE: Style = display(19.0, 650, 22.8).spaced(-0.3);
pub const SUBTITLE_STYLE: Style = text(12.0, 400);
/// Texte courant et texte des bulles.
pub const BODY_STYLE: Style = text(13.0, 400);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Settings, ACCENTS};
    use crate::ui::Theme;
    use serde_json::{json, Map, Value};
    use std::fmt::Write;
    use std::path::Path;

    const HEAD: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
        <!-- Produit par src/ui/tokens.rs : ne pas modifier à la main.\n     \
        AERIA_WRITE_ANDROID=1 cargo test ressources_android -->\n<resources>\n";

    /// `#AARRGGBB` d'Android.
    fn argb(c: Color) -> String {
        let b = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02X}{:02X}{:02X}{:02X}", b(c.a), b(c.r), b(c.g), b(c.b))
    }

    fn theme(name: &str) -> Theme {
        let v: Map<String, Value> = json!({ "theme": name }).as_object().unwrap().clone();
        Theme::new(&Settings::read(&v))
    }

    /// Couleurs d'un thème (`values/` = clair, `values-night/` = sombre).
    fn colors(t: &Theme) -> String {
        let mut s = String::from(HEAD);
        for (name, c) in [
            ("fill", t.fill),
            ("fg", t.fg),
            ("fg2", t.fg2),
            ("fg3", t.fg3),
            ("glass_a", t.glass_a),
            ("glass_b", t.glass_b),
            ("stroke", t.stroke),
            ("stroke_hi", t.stroke_hi),
            ("hover", t.hover),
            ("press", t.press),
            ("field", t.field),
            ("shadow", t.shadow),
        ] {
            let _ = writeln!(s, "    <color name=\"aeria_{name}\">{}</color>", argb(c));
        }
        let _ = writeln!(s, "    <item name=\"aeria_blob\" format=\"float\" type=\"dimen\">{:.2}</item>", t.blob);
        s + "</resources>\n"
    }

    /// Ce qui ne dépend pas du thème : accents, halo, rayons, textes.
    fn common() -> String {
        let mut s = String::from(HEAD);
        for (name, a, b) in ACCENTS {
            let _ = writeln!(s, "    <color name=\"aeria_accent_{name}\">{}</color>", argb(Color::hex(a)));
            let _ = writeln!(s, "    <color name=\"aeria_accent2_{name}\">{}</color>", argb(Color::hex(b)));
        }
        let (_, a, b) = ACCENTS[0];
        let _ = writeln!(s, "    <color name=\"aeria_accent\">{}</color>", argb(Color::hex(a)));
        let _ = writeln!(s, "    <color name=\"aeria_accent2\">{}</color>", argb(Color::hex(b)));
        let _ = writeln!(s, "    <color name=\"aeria_halo_pink\">{}</color>", argb(HALO_PINK));
        let _ = writeln!(s, "    <dimen name=\"aeria_radius_shell\">{}dp</dimen>", SHELL_RADIUS);
        let _ = writeln!(s, "    <dimen name=\"aeria_radius_field\">{}dp</dimen>", FIELD_RADIUS);
        let _ = writeln!(s, "    <dimen name=\"aeria_radius_bubble\">{}dp</dimen>", BUBBLE_RADIUS);
        let _ = writeln!(s, "    <dimen name=\"aeria_radius_bubble_tail\">{}dp</dimen>", BUBBLE_TAIL);
        let morph: Vec<String> = ORB_MORPH.iter().flatten().map(|v| format!("        <item>{}</item>", *v as i32)).collect();
        let _ = writeln!(s, "    <integer-array name=\"aeria_orb_morph\">\n{}\n    </integer-array>", morph.join("\n"));
        let _ = writeln!(s, "    <integer name=\"aeria_orb_morph_ms\">{}</integer>", ORB_IDLE.0);
        let _ = writeln!(s, "    <integer name=\"aeria_orb_spin_ms\">{}</integer>", ORB_IDLE.1);
        for (name, st) in [("title", TITLE_STYLE), ("subtitle", SUBTITLE_STYLE), ("body", BODY_STYLE)] {
            let _ = writeln!(s, "    <dimen name=\"aeria_text_{name}\">{}sp</dimen>", st.size);
            let _ = writeln!(s, "    <integer name=\"aeria_weight_{name}\">{}</integer>", st.weight);
        }
        // letterSpacing d'Android : en em (fraction de la taille du texte)
        let em = TITLE_STYLE.spacing / TITLE_STYLE.size;
        let _ = writeln!(s, "    <item name=\"aeria_spacing_title\" format=\"float\" type=\"dimen\">{em:.3}</item>");
        s + "</resources>\n"
    }

    #[test]
    fn ressources_android() {
        let res = Path::new(env!("CARGO_MANIFEST_DIR")).join("android/app/src/main/res");
        if !res.exists() {
            return; // pas d'appli Android dans cet arbre
        }
        let files = [
            ("values/aeria_tokens.xml", common()),
            ("values/aeria_theme.xml", colors(&theme("light"))),
            ("values-night/aeria_theme.xml", colors(&theme("dark"))),
        ];
        let write = std::env::var_os("AERIA_WRITE_ANDROID").is_some();
        for (rel, want) in files {
            let p = res.join(rel);
            if write {
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(&p, &want).unwrap();
            }
            let have = std::fs::read_to_string(&p).unwrap_or_default().replace("\r\n", "\n");
            assert!(have == want, "{rel} n'est plus à jour : AERIA_WRITE_ANDROID=1 cargo test ressources_android");
        }
    }
}
