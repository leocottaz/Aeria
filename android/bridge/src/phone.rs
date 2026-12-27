//! Ce que le téléphone demande au cœur, sans JNI : JSON en octets, donc testable sur le PC.

use aeria_core::sync::{self, Change, Ledger, LISTS};
use serde_json::{json, Value};

/// Version des empreintes du registre. Avant la 2, elles étaient calculées en Kotlin sur un texte JSON différent
/// (« / » écrit « \/ ») : voir `upgrade`.
const PRINTS: u64 = 2;

/// Listes gardées sur le téléphone : toutes, sauf les photos de profil, que lui n'affiche pas.
pub fn lists() -> impl Iterator<Item = &'static str> {
    LISTS.into_iter().filter(|k| *k != "faces")
}

fn read(b: &[u8]) -> Value {
    let mut v = serde_json::from_slice(b).unwrap_or(Value::Null);
    whole(&mut v);
    v
}

/// `org.json` réécrit 1.0 en 1 : sans cela, un élément reçu tel quel semblerait modifié ici.
fn whole(v: &mut Value) {
    match v {
        Value::Number(n) if n.is_f64() => {
            let f = n.as_f64().unwrap_or(0.0);
            if f.fract() == 0.0 && f.abs() < 9e15 {
                *v = json!(f as i64);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(whole),
        Value::Object(o) => o.values_mut().for_each(whole),
        _ => {}
    }
}

fn ledger(b: &[u8]) -> Ledger {
    Ledger::read(Some(read(b)))
}

fn write(l: &Ledger) -> Value {
    let mut v = l.json();
    v["prints"] = json!(PRINTS);
    v
}

fn changes(v: &Value) -> Vec<Change> {
    v.as_array().into_iter().flatten().filter_map(Change::read).collect()
}

/// Le registre vient d'une version d'avant le cœur commun.
pub fn outdated(l: &[u8]) -> bool {
    let v = read(l);
    v.get("known").is_some() && v["prints"].as_u64().unwrap_or(0) < PRINTS
}

/// Reprend un registre d'avant. `lists` : `{"todos": […], "settings": {…}, …}`, tel que gardé sur le téléphone.
/// Rien ne change de date et rien n'est à envoyer : sinon tout partirait, daté de maintenant, par-dessus le PC.
pub fn upgrade(l: &[u8], lists: &[u8]) -> Vec<u8> {
    let mut l = ledger(l);
    for (kind, v) in read(lists).as_object().into_iter().flatten() {
        l.rehash(kind, v);
    }
    write(&l).to_string().into_bytes()
}

/// Registre après une modification faite ici ; `None` si rien n'a changé.
pub fn diff(l: &[u8], kind: &str, list: &[u8], now: i64, auto: bool) -> Option<Vec<u8>> {
    let (mut l, list) = (ledger(l), read(list));
    let found = if auto { l.diff_auto(kind, &list, now) } else { l.diff(kind, &list, now) };
    (!found.is_empty()).then(|| write(&l).to_string().into_bytes())
}

/// Prochain envoi : `{"blob": …, "changes": […]}` ; `None` s'il n'y a rien. Un élément trop gros reste ici.
pub fn next(l: &[u8], key: &[u8; 32], space: &str) -> Option<Vec<u8>> {
    let mut queue = ledger(l).outbox;
    queue.retain(|c| !c.too_big());
    let batch = sync::batch(&queue);
    let blob = (!batch.is_empty()).then(|| sync::seal(key, space, &sync::pack("tel", batch)))?;
    let list: Vec<Value> = batch.iter().map(Change::json).collect();
    Some(json!({"blob": blob, "changes": list}).to_string().into_bytes())
}

/// Registre une fois l'envoi `done` (réponse de `next`) reçu par le serveur.
pub fn sent(l: &[u8], done: &[u8]) -> Vec<u8> {
    let mut l = ledger(l);
    l.sent(&changes(&read(done)["changes"]));
    write(&l).to_string().into_bytes()
}

/// Lit une réponse du serveur (`{"items": […], "last": n}`) : `{"ledger": …, "changes": {"todos": […]}, "lost": n}`,
/// avec les seuls changements qui l'emportent, et le nombre d'envois illisibles.
pub fn receive(l: &[u8], key: &[u8; 32], space: &str, reply: &[u8]) -> Vec<u8> {
    let (mut l, reply) = (ledger(l), read(reply));
    let (mut won, mut lost) = (json!({}), 0);
    for it in reply["items"].as_array().into_iter().flatten() {
        let Some(plain) = sync::open(key, space, it["blob"].as_str().unwrap_or("")) else {
            lost += 1;
            continue;
        };
        for mut c in sync::unpack(&plain) {
            c.data.iter_mut().for_each(whole);
            if (c.kind == "settings" || lists().any(|k| k == c.kind)) && l.accept(&c) {
                let of = &mut won[c.kind.as_str()];
                if of.is_null() {
                    *of = json!([]);
                }
                of.as_array_mut().unwrap().push(c.json());
            }
        }
    }
    l.seen = reply["last"].as_u64().unwrap_or(l.seen);
    json!({"ledger": write(&l), "changes": won, "lost": lost}).to_string().into_bytes()
}

/// Applique à une liste (ou aux réglages) les changements rendus par `receive`.
pub fn apply(kind: &str, v: &[u8], won: &[u8]) -> Vec<u8> {
    let (v, won) = (read(v), changes(&read(won)));
    let out = if kind == "settings" {
        let mut m = v.as_object().cloned().unwrap_or_default();
        won.iter().for_each(|c| sync::apply_setting(&mut m, c));
        Value::Object(m)
    } else {
        let mut list = v.as_array().into_iter().flatten().filter_map(|x| x.as_object().cloned()).collect();
        won.iter().for_each(|c| sync::apply_list(&mut list, c));
        Value::Array(list.into_iter().map(Value::Object).collect())
    };
    out.to_string().into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use aeria_core::sha256::Sha256;

    const KEY: [u8; 32] = [7; 32];

    fn b(v: &Value) -> Vec<u8> {
        v.to_string().into_bytes()
    }

    /// Empreinte telle que la calculait `AeriaSync.kt` : `JSONObject.toString()` d'Android écrit « / » « \/ ».
    fn kotlin(v: &Value) -> String {
        let mut h = Sha256::default();
        h.update(v.to_string().replace('/', "\\/").as_bytes());
        h.hex()[..16].into()
    }

    #[test]
    fn ancien_registre_repris_sans_rien_renvoyer() {
        let note = json!({"id": "n1", "title": "Été 🌞", "html": "<p>a <b>b</b></p>"});
        let todo = json!({"id": "t1", "text": "x", "done": false});
        let waiting = json!({"k": "todos", "id": "t1", "t": 50, "d": todo});
        let old = json!({
            "seen": 12,
            "known": {
                "notes": {"n1": [40, kotlin(&note)], "parti": [41, ""]},
                "todos": {"t1": [50, kotlin(&todo)]},
                "settings": {"theme": [30, kotlin(&json!({"v": "a/b"}))]},
            },
            "outbox": [waiting],
        });
        assert!(outdated(&b(&old)) && !outdated(b"") && !outdated(b"{}"));
        let (notes, todos) = (json!([note]), json!([todo]));
        // Sans la reprise, la note semblerait modifiée maintenant.
        assert!(diff(&b(&old), "notes", &b(&notes), 9_999, false).is_some());
        let new = upgrade(&b(&old), &b(&json!({"notes": notes, "todos": todos, "settings": {"theme": "a/b"}})));
        assert!(!outdated(&new));
        assert_eq!(diff(&new, "notes", &b(&notes), 9_999, false), None);
        assert_eq!(diff(&new, "todos", &b(&todos), 9_999, false), None);
        let v = read(&new);
        assert_eq!((&v["seen"], &v["outbox"]), (&json!(12), &json!([waiting])));
        assert_eq!((&v["known"]["notes"]["n1"][0], &v["known"]["notes"]["parti"]), (&json!(40), &json!([41, ""])));
    }

    #[test]
    fn aller_retour_entre_deux_telephones() {
        let list = json!([{"id": "n1", "html": "<p>a/b é 🌞</p>", "size": 1.0, "ratio": 0.5}]);
        let one = diff(b"", "notes", &b(&list), 100, false).unwrap();
        let out = next(&one, &KEY, "s").unwrap();
        let one = sent(&one, &out);
        assert_eq!(next(&one, &KEY, "s"), None);
        let reply = json!({"items": [{"blob": read(&out)["blob"]}, {"blob": "AAAA"}], "last": 3});
        let r = read(&receive(b"", &KEY, "s", &b(&reply)));
        assert_eq!((&r["lost"], &r["ledger"]["seen"]), (&json!(1), &json!(3)));
        let got = apply("notes", b"[]", &b(&r["changes"]["notes"]));
        assert_eq!(read(&got), read(&b(&list)));
        assert_eq!(diff(&b(&r["ledger"]), "notes", &got, 200, false), None, "reçu n'est pas modifié");
        let other = read(&receive(b"", &[8; 32], "s", &b(&reply)));
        assert_eq!(other["lost"], 2, "mauvaise clé");
    }

    #[test]
    fn reglages_et_photos() {
        let c = |k: &str, id: &str, d: Value| Change { kind: k.into(), id: id.into(), t: 5, data: Some(d) };
        let plain = sync::pack("pc", &[c("settings", "theme", json!({"v": "light"})), c("faces", "me", json!({"id": "me"}))]);
        let reply = json!({"items": [{"blob": sync::seal(&KEY, "s", &plain)}], "last": 1});
        let r = read(&receive(b"", &KEY, "s", &b(&reply)));
        assert!(r["changes"]["faces"].is_null() && r["ledger"]["known"]["faces"].is_null());
        assert_eq!(apply("settings", b"{\"x\":1}", &b(&r["changes"]["settings"])), b"{\"x\":1,\"theme\":\"light\"}");
    }
}
