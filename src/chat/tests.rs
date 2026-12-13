//! Tours complets de conversation, réponses des services écrites à la main : rien ne sort du PC.

use super::*;
use crate::store::Store;

struct Bench {
    m: Model,
    cmds: Vec<Cmd>,
    c: Chat,
}

impl Bench {
    /// Dossier neuf, avec les réglages donnés.
    fn new(name: &str, settings: Value) -> Bench {
        let dir = std::env::temp_dir().join(format!("aeria-chat-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::at(dir.join("data")); // les clés vont dans le dossier parent
        store.save("settings", &settings).unwrap();
        let m = Model::load(store);
        let c = Chat::load(&m);
        Bench { m, cmds: Vec::new(), c }
    }
    fn go<R>(&mut self, f: impl FnOnce(&mut Chat, &mut World) -> R) -> R {
        f(&mut self.c, &mut World { m: &mut self.m, cmds: &mut self.cmds, music: None })
    }
    fn send(&mut self, t: &str) {
        self.go(|c, w| c.send(w, t));
    }
    fn wire(&mut self, n: Wire) {
        let id = self.c.turn.as_ref().and_then(|t| t.req).expect("aucune requête en cours");
        self.go(|c, w| c.wire(w, id, n));
    }
    fn key(&mut self, slot: &'static str) {
        assert!(crate::keys::save(self.m.keys_dir(), slot, "cle-fictive-1234"));
        self.c.read_keys(&self.m);
    }
    /// Réponse complète de Claude Code.
    fn pro(&mut self, text: &str) {
        let ev = |v: Value| json!({"type": "stream_event", "event": v}).to_string() + "\n";
        self.wire(Wire::Lines(ev(json!({"type": "message_start"}))));
        self.wire(Wire::Lines(ev(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}))));
        self.wire(Wire::Lines(ev(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}}))));
        self.wire(Wire::Lines(json!({"type": "result", "is_error": false, "session_id": "s1"}).to_string() + "\n"));
        self.done();
    }
    /// Réponse complète de l'API : blocs et raison d'arrêt.
    fn api(&mut self, blocks: &[Value], stop: &str) {
        let mut out = String::new();
        let mut ev = |v: Value| out += &format!("data: {v}\n\n");
        ev(json!({"type": "message_start"}));
        for (i, b) in blocks.iter().enumerate() {
            let (mut first, mut delta) = (b.clone(), Value::Null);
            if let Some(input) = b.get("input") {
                first["input"] = json!({});
                delta = json!({"type": "input_json_delta", "partial_json": input.to_string()});
            }
            ev(json!({"type": "content_block_start", "index": i, "content_block": first}));
            if !delta.is_null() {
                ev(json!({"type": "content_block_delta", "index": i, "delta": delta}));
            }
            ev(json!({"type": "content_block_stop", "index": i}));
        }
        ev(json!({"type": "message_delta", "delta": {"stop_reason": stop}}));
        // Coupé n'importe où, comme sur le réseau.
        let cut = (0..=out.len() / 2).rev().find(|&i| out.is_char_boundary(i)).unwrap();
        self.wire(Wire::Lines(out[..cut].into()));
        self.wire(Wire::Lines(out[cut..].into()));
        self.done();
    }
    fn done(&mut self) {
        self.wire(Wire::Done { exit: 0, err: String::new() });
    }
    fn last_body(&self) -> Value {
        match self.cmds.last() {
            Some(Cmd::Http(a)) => serde_json::from_str(&a.body).unwrap(),
            c => panic!("requête attendue, reçu {c:?}"),
        }
    }
}

fn txt(t: &str) -> Value {
    json!({"type": "text", "text": t})
}

#[test]
fn abonnement_avec_actions() {
    let mut b = Bench::new("pro", json!({"backend": "pro"}));
    b.send("Note ça");
    let Some(Cmd::Claude(j)) = b.cmds.last() else { panic!() };
    assert!(j.session.is_empty() && j.prompt.starts_with("[Contexte : ") && j.prompt.ends_with("\n\nNote ça"), "{}", j.prompt);
    assert!(j.prompt.contains("[Tâches à faire : aucune]"));
    b.pro("C'est fait.\n[[tache!|Acheter du pain]]\n[[rappel|2099-01-01T18:00|daily|Appeler Camille]]");
    assert!(!b.c.busy());
    assert_eq!(b.m.open_todos().len(), 1);
    assert!(b.m.todos[0].b("star"));
    assert_eq!(b.m.reminders[0].s("repeat"), "daily");
    // demande, réponse (texte et deux appels), résultats
    assert_eq!(b.c.messages.len(), 3);
    assert_eq!(content(&b.c.messages[1]).len(), 3);
    assert_eq!(b.c.messages[1]["content"][0]["text"], "C'est fait.");
    assert!(content(&b.c.messages[2]).iter().all(|r| r["is_error"] != true));
    assert_eq!(b.c.answer_text(), "C'est fait.");

    // La suite reprend la même session, et tout est relu du disque.
    b.send("Merci");
    let Some(Cmd::Claude(j)) = b.cmds.last() else { panic!() };
    assert_eq!(j.session, "s1");
    b.pro("De rien.");
    let again = Chat::load(&b.m);
    assert_eq!((again.messages.len(), again.session.as_str()), (5, "s1"));
}

#[test]
fn abonnement_relit_les_notes() {
    let mut b = Bench::new("notes", json!({"backend": "pro"}));
    b.m.add_note_text("Une idée");
    b.send("Relis mes notes");
    b.pro("Je regarde.\n[[revue|]]");
    let Some(Cmd::Claude(j)) = b.cmds.last() else { panic!() };
    assert!(b.c.busy() && j.prompt.starts_with("[Notes de l'utilisateur lues par le dock :") && j.prompt.contains("Une idée"));
    b.pro("Je propose.\n[[modif|1|Plus clair|Idées|Une idée\\n- détaillée]]");
    assert!(!b.c.busy());
    let use_id = b.c.messages[3]["content"][1]["id"].as_str().unwrap().to_string();
    assert_eq!(b.c.review.props.by[&use_id]["status"], "pending");
    b.go(|c, w| c.review.answer(w.m, &use_id, true));
    assert_eq!(b.c.review.props.by[&use_id]["status"], "applied");
}

#[test]
fn cle_api_avec_outils() {
    let mut b = Bench::new("api", json!({"backend": "api"}));
    b.send("Bonjour");
    assert!(!b.c.busy() && b.c.toast.take().is_some(), "sans clé, rien ne part");
    assert_eq!(b.c.restore.take().as_deref(), Some("Bonjour"));
    b.key(crate::keys::ANTHROPIC);
    b.send("Cherche la facture");
    b.api(
        &[txt("Je cherche."), json!({"type": "tool_use", "id": "t1", "name": "search_files", "input": {"words": "facture", "extension": "pdf"}})],
        "tool_use",
    );
    let Some(Cmd::Search { id, words, ext, .. }) = b.cmds.last() else { panic!() };
    assert_eq!((words.as_str(), ext.as_str()), ("facture", "pdf"));
    let id = *id;
    let file = tools::file_value("C:\\Users\\x\\Documents\\facture.pdf", now_ms(), 2048);
    b.go(|c, w| c.on_found(w, id, Ok(vec![file])));
    let body = b.last_body();
    let sent = body["messages"].as_array().unwrap();
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[2]["content"][0]["tool_use_id"], "t1");
    assert!(sent[1]["content"][0].get("_complete").is_none(), "nos champs internes ne partent pas");

    b.api(&[json!({"type": "tool_use", "id": "t2", "name": "open_file", "input": {"number": 1}})], "tool_use");
    assert!(b.cmds.iter().any(|c| matches!(c, Cmd::File(p) if p.ends_with("facture.pdf"))));
    b.api(&[txt("Voilà, elle est ouverte.")], "end_turn");
    assert!(!b.c.busy());
    assert_eq!(b.c.answer_text(), "Je cherche.\n\nVoilà, elle est ouverte.");
}

#[test]
fn arret_et_erreurs() {
    let mut b = Bench::new("arret", json!({"backend": "api"}));
    b.key(crate::keys::ANTHROPIC);
    // Arrêté avant d'avoir dit quoi que ce soit : le texte revient dans la saisie.
    b.send("Un");
    b.go(|c, w| c.cancel(w));
    assert!(matches!(b.cmds.last(), Some(Cmd::Cancel(_))));
    b.wire(Wire::Cancelled);
    assert_eq!((b.c.messages.len(), b.c.restore.take().as_deref()), (0, Some("Un")));

    // Arrêté en cours de phrase : ce qui est écrit reste.
    b.send("Deux");
    let ev = json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": "Il était"}});
    b.wire(Wire::Lines(format!("data: {ev}\n\n")));
    b.wire(Wire::Cancelled);
    assert_eq!((b.c.messages.len(), b.c.answer_text()), (2, "Il était".to_string()));

    // Arrêté pendant un outil : chaque appel garde un résultat, et l'arrivée tardive est ignorée.
    b.send("Trois");
    b.api(&[json!({"type": "tool_use", "id": "t1", "name": "search_files", "input": {"words": "x"}})], "tool_use");
    let Some(Cmd::Search { id, .. }) = b.cmds.last() else { panic!() };
    let id = *id;
    b.go(|c, w| c.cancel(w));
    assert!(!b.c.busy());
    assert_eq!(b.c.messages.last().unwrap()["content"][0]["is_error"], true);
    let n = b.c.messages.len();
    b.go(|c, w| c.on_found(w, id, Ok(Vec::new())));
    assert_eq!(b.c.messages.len(), n);

    b.send("Quatre");
    b.wire(Wire::Failed(401, String::new()));
    assert_eq!(b.c.notice.as_deref(), Some("Clé API invalide ou révoquée."));
    assert_eq!((b.c.messages.len(), b.c.restore.take().as_deref()), (n, Some("Quatre")));
}

#[test]
fn secours_gratuit() {
    let mut b = Bench::new("secours", json!({"backend": "pro", "freeFallback": true, "freeService": "gemini"}));
    b.key(Route::Gemini.slot());
    b.send("Bonjour");
    b.wire(Wire::Lines(json!({"type": "result", "is_error": true, "result": "You've hit your limit"}).to_string() + "\n"));
    b.done();
    assert!(b.c.busy(), "le modèle gratuit prend le relais");
    assert_eq!(b.last_body()["stream"], true);
    let chunk = |d: Value| Wire::Lines(format!("data: {}\n\n", json!({"choices": [{"delta": d}]})));
    b.wire(chunk(json!({"content": "Salut "})));
    b.wire(chunk(json!({"content": "toi"})));
    b.wire(chunk(json!({"tool_calls": [{"index": 0, "id": "a", "function": {"name": "create_todo", "arguments": "{\"te"}}]})));
    b.wire(chunk(json!({"tool_calls": [{"index": 0, "function": {"arguments": "xt\":\"Lait\"}"}}]})));
    b.done();
    assert_eq!(b.m.todos[0].s("text"), "Lait");
    assert!(b.c.busy(), "la réponse continue après l'outil");
    b.wire(chunk(json!({"content": "C'est noté."})));
    b.done();
    let via = &b.c.messages[1]["via"];
    assert!(!obj(via).s("reason").is_empty() && !obj(via).s("name").is_empty());
    assert_eq!(b.c.answer_text(), "Salut toi\n\nC'est noté.");
}

#[test]
fn rien_de_personnel_sur_le_disque() {
    let shot = json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "a",
        "content": [{"type": "image", "source": {"data": "SECRET"}}]}]});
    assert!(!slim(&shot).to_string().contains("SECRET"));
    let files = json!({"role": "user", "files": [{"name": "a.png"}], "content": [{"type": "image", "source": {"data": "SECRET"}}, txt("Vois")]});
    let s = slim(&files).to_string();
    assert!(!s.contains("SECRET") && s.contains("Vois") && s.contains("a.png"));
}
