//! Compte de synchro : clés tirées du mot de passe, forme d'un pseudo.

/// Tours de PBKDF2 sur le mot de passe. Changer ce nombre (ou les préfixes de `derive`) rend les comptes
/// existants inaccessibles.
const ROUNDS: u32 = 200_000;

/// Adresse telle qu'elle désigne un compte, au serveur comme dans `derive`.
pub fn email(typed: &str) -> String {
    typed.trim().to_lowercase()
}

/// Du mot de passe : la preuve de connexion (seule envoyée au serveur) et la clé de chiffrement (gardée ici).
/// Le serveur ne voit jamais le mot de passe et ne peut donc pas en tirer la clé.
pub fn derive(typed: &str, password: &str) -> (String, [u8; 32]) {
    let e = email(typed);
    let pbkdf2 = |what: &str| crate::sha256::pbkdf2(password.as_bytes(), format!("aeria-sync-{what}:{e}").as_bytes(), ROUNDS);
    let auth = pbkdf2("auth").iter().map(|b| format!("{b:02x}")).collect();
    (auth, pbkdf2("key"))
}

/// Forme d'un pseudo ; le relais réserve en plus quelques noms.
pub fn valid_name(s: &str) -> bool {
    (3..=20).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "lent sans optimisation (2 × 200 000 tours)"]
    fn derivation_stable() {
        let (auth, key) = derive(" Moi@Exemple.fr", "correct horse");
        assert_eq!(derive("moi@exemple.fr", "correct horse"), (auth.clone(), key));
        assert_ne!(derive("moi@exemple.fr", "correct horsE").1, key);
        // Valeurs de hashlib.pbkdf2_hmac de Python. Les changer couperait tous les comptes.
        assert_eq!(auth, "fe5c3e7d389ba172a3929ecaf2b40b8ced4645e49daf37587aa16adf9215a19f");
        let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "6a7f05c3f792a32869bd384d6fea83bb2db9c2bd54ad76d8a249cb4fa15fab8a");
    }
}
