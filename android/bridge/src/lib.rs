//! Pont JNI entre l'appli Android (`Core.kt`) et les règles communes (`core/`). Textes et JSON passent en octets
//! UTF-8 : les chaînes de JNI abîment les emojis. Une panique devient une exception, jamais un arrêt de l'appli.

mod phone;

use aeria_core::{account, code, files, note, reminder, sync};
use jni::objects::{JByteArray, JClass, JLongArray};
use jni::sys::{jboolean, jbyteArray, jint, jlong, jlongArray};
use jni::JNIEnv;
use std::panic::{catch_unwind, AssertUnwindSafe};

type Got<T> = Result<T, String>;

/// Lance `f` ; une erreur ou une panique est levée côté Kotlin, qui reçoit `none`.
fn run<'a, T>(env: &mut JNIEnv<'a>, none: T, f: impl FnOnce(&mut JNIEnv<'a>) -> Got<T>) -> T {
    let r = catch_unwind(AssertUnwindSafe(|| f(env))).unwrap_or_else(|_| Err("erreur interne".into()));
    r.unwrap_or_else(|e| {
        if !env.exception_check().unwrap_or(false) {
            let _ = env.throw_new("java/lang/IllegalStateException", e);
        }
        none
    })
}

fn bytes(env: &JNIEnv, a: &JByteArray) -> Got<Vec<u8>> {
    env.convert_byte_array(a).map_err(|e| e.to_string())
}

fn text(env: &JNIEnv, a: &JByteArray) -> Got<String> {
    String::from_utf8(bytes(env, a)?).map_err(|e| e.to_string())
}

fn key(env: &JNIEnv, a: &JByteArray) -> Got<[u8; 32]> {
    bytes(env, a)?.try_into().map_err(|_| "clé de 32 octets attendue".into())
}

fn give(env: &JNIEnv, b: &[u8]) -> Got<jbyteArray> {
    env.byte_array_from_slice(b).map(|a| a.into_raw()).map_err(|e| e.to_string())
}

fn give_if(env: &JNIEnv, b: Option<Vec<u8>>) -> Got<jbyteArray> {
    b.map_or(Ok(std::ptr::null_mut()), |b| give(env, &b))
}

/// Fonctions qui rendent des octets (ou `null`).
macro_rules! calls {
    ($($name:ident($env:ident $(, $arg:ident: $ty:ty)*) $body:block)*) => {$(
        #[no_mangle]
        pub extern "system" fn $name<'a>(mut env: JNIEnv<'a>, _: JClass<'a> $(, $arg: $ty)*) -> jbyteArray {
            run(&mut env, std::ptr::null_mut(), |$env| $body)
        }
    )*};
}

calls! {
    // ---- synchro (voir `phone.rs`)
    Java_fr_aeria_assistant_Core_lists(env) {
        give(env, phone::lists().collect::<Vec<_>>().join(",").as_bytes())
    }
    Java_fr_aeria_assistant_Core_upgrade(env, ledger: JByteArray<'a>, lists: JByteArray<'a>) {
        give(env, &phone::upgrade(&bytes(env, &ledger)?, &bytes(env, &lists)?))
    }
    Java_fr_aeria_assistant_Core_diff(env, ledger: JByteArray<'a>, kind: JByteArray<'a>, list: JByteArray<'a>, now: jlong, auto: jboolean) {
        give_if(env, phone::diff(&bytes(env, &ledger)?, &text(env, &kind)?, &bytes(env, &list)?, now, auto != 0))
    }
    Java_fr_aeria_assistant_Core_next(env, ledger: JByteArray<'a>, k: JByteArray<'a>, space: JByteArray<'a>) {
        give_if(env, phone::next(&bytes(env, &ledger)?, &key(env, &k)?, &text(env, &space)?))
    }
    Java_fr_aeria_assistant_Core_sent(env, ledger: JByteArray<'a>, done: JByteArray<'a>) {
        give(env, &phone::sent(&bytes(env, &ledger)?, &bytes(env, &done)?))
    }
    Java_fr_aeria_assistant_Core_receive(env, ledger: JByteArray<'a>, k: JByteArray<'a>, space: JByteArray<'a>, reply: JByteArray<'a>) {
        give(env, &phone::receive(&bytes(env, &ledger)?, &key(env, &k)?, &text(env, &space)?, &bytes(env, &reply)?))
    }
    Java_fr_aeria_assistant_Core_apply(env, kind: JByteArray<'a>, list: JByteArray<'a>, won: JByteArray<'a>) {
        give(env, &phone::apply(&text(env, &kind)?, &bytes(env, &list)?, &bytes(env, &won)?))
    }

    // ---- compte et chiffrement
    Java_fr_aeria_assistant_Core_email(env, typed: JByteArray<'a>) {
        give(env, account::email(&text(env, &typed)?).as_bytes())
    }
    // Preuve de connexion (64 caractères hexadécimaux) puis clé (32 octets).
    Java_fr_aeria_assistant_Core_derive(env, email: JByteArray<'a>, password: JByteArray<'a>) {
        let (auth, key) = account::derive(&text(env, &email)?, &text(env, &password)?);
        give(env, &[auth.as_bytes(), &key].concat())
    }
    Java_fr_aeria_assistant_Core_seal(env, k: JByteArray<'a>, aad: JByteArray<'a>, plain: JByteArray<'a>) {
        give(env, &sync::seal_raw(&key(env, &k)?, &text(env, &aad)?, &bytes(env, &plain)?))
    }
    Java_fr_aeria_assistant_Core_open(env, k: JByteArray<'a>, aad: JByteArray<'a>, raw: JByteArray<'a>) {
        // Clé d'une annonce mal faite : illisible, comme avec une mauvaise clé.
        let Ok(k) = key(env, &k) else { return Ok(std::ptr::null_mut()) };
        give_if(env, sync::open_raw(&k, &text(env, &aad)?, &bytes(env, &raw)?))
    }

    // ---- fichiers
    Java_fr_aeria_assistant_Core_safeName(env, name: JByteArray<'a>) {
        give(env, files::safe_name(&text(env, &name)?).as_bytes())
    }
    Java_fr_aeria_assistant_Core_partAad(env, space: JByteArray<'a>, id: JByteArray<'a>, n: jint) {
        give(env, files::part_aad(&text(env, &space)?, &text(env, &id)?, n as usize).as_bytes())
    }
    Java_fr_aeria_assistant_Core_directAad(env, id: JByteArray<'a>, n: jint) {
        give(env, files::direct_aad(&text(env, &id)?, n as usize).as_bytes())
    }

    // ---- messages reçus
    Java_fr_aeria_assistant_Core_code(env, message: JByteArray<'a>) {
        give_if(env, code::find(&text(env, &message)?).map(String::into_bytes))
    }

    // ---- notes
    // Texte UTF-16 (petit-boutiste), puis un octet de style par unité : trois octets par unité en tout.
    Java_fr_aeria_assistant_Core_noteLines(env, html: JByteArray<'a>) {
        let (text, style) = note::to_marked(&note::parse(&text(env, &html)?));
        let mut out: Vec<u8> = text.iter().flat_map(|u| u.to_le_bytes()).collect();
        out.extend(style);
        give(env, &out)
    }
    Java_fr_aeria_assistant_Core_noteHtml(env, lines: JByteArray<'a>, style: JByteArray<'a>) {
        give(env, note::to_html(&note::from_marked(&units(&bytes(env, &lines)?), &bytes(env, &style)?)).as_bytes())
    }
}

fn units(b: &[u8]) -> Vec<u16> {
    b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
}

#[no_mangle]
pub extern "system" fn Java_fr_aeria_assistant_Core_outdated<'a>(mut env: JNIEnv<'a>, _: JClass<'a>, ledger: JByteArray<'a>) -> jboolean {
    run(&mut env, 0, |env| Ok(phone::outdated(&bytes(env, &ledger)?) as jboolean))
}

/// Longueur du marqueur de paragraphe au début d'une ligne (UTF-16), 0 sinon.
#[no_mangle]
pub extern "system" fn Java_fr_aeria_assistant_Core_noteMarker<'a>(mut env: JNIEnv<'a>, _: JClass<'a>, line: JByteArray<'a>) -> jint {
    run(&mut env, 0, |env| Ok(note::marker(&units(&bytes(env, &line)?)).1 as jint))
}

/// Morceaux d'un envoi, à plat : fichier, début, longueur, fichier…
#[no_mangle]
pub extern "system" fn Java_fr_aeria_assistant_Core_parts<'a>(mut env: JNIEnv<'a>, _: JClass<'a>, sizes: JLongArray<'a>) -> jlongArray {
    run(&mut env, std::ptr::null_mut(), |env| {
        let fail = |e: jni::errors::Error| e.to_string();
        let mut got = vec![0; env.get_array_length(&sizes).map_err(fail)? as usize];
        env.get_long_array_region(&sizes, 0, &mut got).map_err(fail)?;
        let sizes: Vec<u64> = got.iter().map(|s| (*s).max(0) as u64).collect();
        let out: Vec<jlong> = files::parts(&sizes).iter().flat_map(|p| [p.0 as jlong, p.1 as jlong, p.2 as jlong]).collect();
        let a = env.new_long_array(out.len() as i32).map_err(fail)?;
        env.set_long_array_region(&a, 0, &out).map_err(fail)?;
        Ok(a.into_raw())
    })
}

#[no_mangle]
pub extern "system" fn Java_fr_aeria_assistant_Core_nextDue<'a>(
    mut env: JNIEnv<'a>, _: JClass<'a>, due: jlong, repeat: JByteArray<'a>, now: jlong,
) -> jlong {
    run(&mut env, 0, |env| Ok(reminder::next(due, &text(env, &repeat)?, now, local)))
}

/// Minutes depuis minuit et jour de la semaine (0 = dimanche), à l'heure de l'appareil.
#[cfg(unix)]
fn local(ms: i64) -> (i64, u32) {
    // `struct tm` : neuf entiers, puis des champs qu'on ne lit pas (56 octets en tout).
    #[repr(C, align(8))]
    struct Tm([i32; 16]);
    extern "C" {
        fn tzset();
        fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm;
    }
    let mut tm = Tm([0; 16]);
    unsafe {
        tzset(); // le fuseau a pu changer depuis le lancement
        localtime_r(&ms.div_euclid(1000), &mut tm);
    }
    (tm.0[2] as i64 * 60 + tm.0[1] as i64, tm.0[6] as u32)
}

/// Windows ne sert qu'aux tests du pont : heure universelle.
#[cfg(not(unix))]
fn local(ms: i64) -> (i64, u32) {
    const DAY: i64 = 86_400_000;
    (ms.rem_euclid(DAY) / 60_000, (ms.div_euclid(DAY) + 4).rem_euclid(7) as u32)
}
