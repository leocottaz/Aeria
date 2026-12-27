//! Actions sur le PC : recherche de fichiers dans l'index de Windows, ouverture, étapes des modes, applis surveillées
//!. Dans une instance d'essai, rien n'est cherché ni ouvert.

use crate::appnotifs::open;
#[cfg(not(windows))]
#[path = "linux/pc.rs"]
mod sys;
#[cfg(not(windows))]
pub use sys::{open_file, pick, pick_files, pick_photo, run_steps, AppWatch};
#[cfg(not(windows))]
use sys::search_all;
use crate::clock::valid_date;
use crate::chat::tools::file_value;
use crate::feed::{Feed, News};
use crate::media::Do;
use crate::model::fold;
#[cfg(windows)]
use crate::platform::wide;
use serde_json::Value;
#[cfg(windows)]
use std::collections::HashSet;
#[cfg(windows)]
use std::mem::offset_of;
#[cfg(windows)]
use std::time::Duration;
#[cfg(windows)]
use windows::core::{w, Interface, Result, GUID, PCWSTR, PWSTR};
#[cfg(windows)]
use windows::Win32::Foundation::*;
#[cfg(windows)]
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
#[cfg(windows)]
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
#[cfg(windows)]
use windows::Win32::System::Com::*;
#[cfg(windows)]
use windows::Win32::System::Diagnostics::ToolHelp::*;
#[cfg(windows)]
use windows::Win32::System::Search::*;
#[cfg(windows)]
use windows::Win32::System::Shutdown::LockWorkStation;
#[cfg(windows)]
use windows::Win32::System::Time::SystemTimeToFileTime;
#[cfg(windows)]
use windows::Win32::System::Variant::*;
#[cfg(windows)]
use windows::Win32::UI::Controls::Dialogs::*;
#[cfg(windows)]
use windows::Win32::UI::Shell::ShellExecuteW;
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const MAX_RESULTS: usize = 15;

// ------------------------------------------------------------------ recherche

#[derive(Debug)]
struct Found {
    path: String,
    /// dernière modification (ms)
    modified: i64,
    size: i64,
}

/// Demande nettoyée : les mots viennent d'un modèle, rien ne doit pouvoir sortir des guillemets de la requête.
struct Query {
    words: Vec<String>,
    exts: Vec<String>,
    from: Option<String>,
    to: Option<String>,
}

impl Query {
    fn new(words: &str, ext: &str, from: &str, to: &str) -> Query {
        let keep = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
        let words = words.split(|c| !keep(c)).filter(|w| !w.is_empty()).take(6).map(str::to_string).collect();
        let mut exts: Vec<String> = Vec::new();
        for e in ext.split(|c: char| !c.is_ascii_alphanumeric()).filter(|e| (1..=8).contains(&e.len())) {
            let e = e.to_ascii_lowercase();
            if exts.len() < 5 && !exts.contains(&e) {
                exts.push(e);
            }
        }
        let date = |s: &str| valid_date(s).then(|| s.to_string());
        Query { words, exts, from: date(from), to: date(to) }
    }

    fn empty(&self) -> bool {
        self.words.is_empty() && self.exts.is_empty() && self.from.is_none() && self.to.is_none()
    }

    #[cfg(windows)]
    /// `name` : seulement le nom du fichier (sinon aussi le contenu) ; `any` : un mot suffit (sinon tous).
    fn sql(&self, home: &str, name: bool, any: bool, top: usize) -> String {
        let word = |w: &String| {
            let c = format!("CONTAINS(System.FileName, '\"{w}*\"')");
            if name { c } else { format!("({c} OR CONTAINS(*, '\"{w}*\"'))") }
        };
        let mut cond = String::new();
        if !self.words.is_empty() {
            let all: Vec<String> = self.words.iter().map(word).collect();
            cond += &format!(" AND ({})", all.join(if any { " OR " } else { " AND " }));
        }
        if !self.exts.is_empty() {
            let all: Vec<String> = self.exts.iter().map(|e| format!("System.FileExtension = '.{e}'")).collect();
            cond += &format!(" AND ({})", all.join(" OR "));
        }
        if let Some(d) = &self.from {
            cond += &format!(" AND System.DateModified >= '{d}'");
        }
        if let Some(d) = &self.to {
            cond += &format!(" AND System.DateModified <= '{d} 23:59:59'");
        }
        let scope = home.replace('\\', "/").replace('\'', "''");
        format!(
            "SELECT TOP {top} System.ItemPathDisplay, System.DateModified, System.Size FROM SystemIndex \
WHERE SCOPE='file:{scope}' AND System.ItemType <> 'Directory' AND NOT System.ItemPathDisplay LIKE '%\\AppData\\%'{cond} \
ORDER BY System.DateModified DESC"
        )
    }
}

/// Nom du fichier d'abord (début de mot > ailleurs), contenu seul en dernier ; tous les mots = bonus.
fn score(path: &str, words: &[String]) -> i32 {
    let name = fold(path.rsplit(['\\', '/']).next().unwrap_or(path));
    let mut named = 0;
    let mut sum = 0;
    for w in words {
        let Some(at) = name.find(w.as_str()) else {
            sum += 1; // trouvé dans le contenu
            continue;
        };
        named += 1;
        sum += if name[..at].chars().last().is_none_or(|c| !c.is_alphanumeric()) { 15 } else { 10 };
    }
    sum + if named > 0 && named == words.len() { 20 } else { 0 }
}

pub fn search(feed: &Feed, id: u64, words: &str, ext: &str, from: &str, to: &str) {
    let (feed, q) = (feed.clone(), Query::new(words, ext, from, to));
    std::thread::spawn(move || {
        let r = if q.empty() {
            Err("Donne au moins un mot, une extension ou une date.".into())
        } else if crate::store::trial() {
            Ok(demo())
        } else {
            #[cfg(windows)]
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let r = search_all(&q);
                CoUninitialize();
                r
            }
            #[cfg(not(windows))]
            Ok(search_all(&q))
        };
        let r = r.map(|l| l.iter().map(|f| file_value(&f.path, f.modified, f.size)).collect::<Vec<Value>>());
        feed.send(News::Found(id, r));
    });
}

/// Nom du fichier d'abord, puis contenu ; sans résultat avec tous les mots, « un des mots » suffit.
#[cfg(windows)]
fn search_all(q: &Query) -> std::result::Result<Vec<Found>, String> {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let (mut seen, mut out) = (HashSet::new(), Vec::<Found>::new());
    let mut run = |out: &mut Vec<Found>, name: bool, any: bool, top: usize| {
        let hits = query(&q.sql(&home, name, any, top)).map_err(str::to_string)?;
        out.extend(hits.into_iter().filter(|h| seen.insert(h.path.to_lowercase())));
        Ok::<(), String>(())
    };
    if !q.words.is_empty() {
        run(&mut out, true, false, 30)?;
    }
    if out.len() < MAX_RESULTS {
        run(&mut out, false, false, 40)?;
    }
    if out.is_empty() && q.words.len() > 1 {
        run(&mut out, false, true, 40)?;
    }
    let words: Vec<String> = q.words.iter().map(|w| fold(w)).collect();
    out.sort_by_key(|f| (-score(&f.path, &words), -f.modified));
    out.truncate(MAX_RESULTS);
    Ok(out)
}

/// Ligne de résultat remplie par OLE DB.
#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct Row {
    status: [u32; 3],
    value: [VARIANT; 3],
}

#[cfg(windows)]
const SQL: GUID = GUID::from_u128(0xc8b521fb_5cf3_11ce_ade5_00aa0044773d); // DBGUID_DEFAULT

/// Exécute la requête sur l'index de Windows.
#[cfg(windows)]
fn query(sql: &str) -> std::result::Result<Vec<Found>, &'static str> {
    let (conn, sql) = (wide("Provider=Search.CollatorDSO;Extended Properties='Application=Windows';"), wide(sql));
    unsafe {
        let init: IDataInitialize = CoCreateInstance(&MSDAINITIALIZE, None, CLSCTX_INPROC_SERVER).map_err(|_| "OLE DB est indisponible.")?;
        let open = || -> Result<IDBCreateSession> {
            let mut db = None;
            init.GetDataSource(None, CLSCTX_INPROC_SERVER.0, PCWSTR(conn.as_ptr()), &IDBInitialize::IID, &mut db)?;
            let db: IDBInitialize = db.ok_or(E_FAIL)?.cast()?;
            db.Initialize()?;
            db.cast()
        };
        let session = open().map_err(|_| "La recherche Windows est indisponible (service Windows Search arrêté ?).")?;
        let run = || -> Result<IRowset> {
            let cmd: IDBCreateCommand = session.CreateSession(None, &IDBCreateCommand::IID)?.cast()?;
            let cmd: ICommandText = cmd.CreateCommand(None, &ICommandText::IID)?.cast()?;
            cmd.SetCommandText(&SQL, PCWSTR(sql.as_ptr()))?;
            let mut rows = None;
            cmd.Execute(None, &IRowset::IID, None, None, Some(&mut rows))?;
            rows.ok_or(E_FAIL)?.cast()
        };
        let rows = run().map_err(|_| "La recherche a échoué.")?;
        read_rows(&rows).map_err(|_| "Lecture des résultats impossible.")
    }
}

#[cfg(windows)]
unsafe fn read_rows(rows: &IRowset) -> Result<Vec<Found>> {
    let bind: [DBBINDING; 3] = std::array::from_fn(|i| DBBINDING {
        iOrdinal: i + 1,
        obValue: offset_of!(Row, value) + i * size_of::<VARIANT>(),
        obStatus: offset_of!(Row, status) + i * size_of::<u32>(),
        dwPart: (DBPART_VALUE.0 | DBPART_STATUS.0) as u32,
        dwMemOwner: DBMEMOWNER_CLIENTOWNED.0 as u32,
        eParamIO: DBPARAMIO_NOTPARAM.0 as u32,
        cbMaxLen: size_of::<VARIANT>(),
        wType: DBTYPE_VARIANT.0 as u16,
        ..Default::default()
    });
    let access: IAccessor = rows.cast()?;
    let mut acc = HACCESSOR::default();
    access.CreateAccessor(DBACCESSOR_ROWDATA.0 as u32, 3, bind.as_ptr(), size_of::<Row>(), &mut acc, None)?;
    let mut out = Vec::new();
    loop {
        let mut handles = [0usize; 10];
        let mut list = [std::ptr::null_mut(); 10];
        list[0] = handles.as_mut_ptr(); // un seul tableau de dix lignes, fourni par nous
        let mut got = 0;
        let more = rows.GetNextRows(0, 0, &mut got, &mut list);
        for h in &handles[..got.min(10)] {
            let mut r = Row::default();
            if rows.GetData(*h, acc, &mut r as *mut Row as _).is_ok() && r.status[0] == DBSTATUS_S_OK.0 as u32 {
                let path = r.value[0].to_string();
                if !path.is_empty() {
                    out.push(Found { path, modified: stamp(&r.value[1]), size: f64::try_from(&r.value[2]).unwrap_or(0.0) as i64 });
                }
            }
        }
        if got > 0 {
            let _ = rows.ReleaseRows(got, handles.as_ptr(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut());
        }
        if more.is_err() || got == 0 {
            break;
        }
    }
    let _ = access.ReleaseAccessor(acc, None);
    Ok(out)
}

/// Date d'un résultat, en ms.
#[cfg(windows)]
unsafe fn stamp(v: &VARIANT) -> i64 {
    let inner = &v.Anonymous.Anonymous;
    let ticks = match inner.vt {
        VT_FILETIME => inner.Anonymous.ullVal,
        VT_DATE => {
            let (mut st, mut ft) = (SYSTEMTIME::default(), FILETIME::default());
            if VariantTimeToSystemTime(inner.Anonymous.date, &mut st) == 0 || SystemTimeToFileTime(&st, &mut ft).is_err() {
                return 0;
            }
            (ft.dwHighDateTime as u64) << 32 | ft.dwLowDateTime as u64
        }
        _ => return 0,
    };
    (ticks.saturating_sub(116_444_736_000_000_000) / 10_000) as i64
}

fn demo() -> Vec<Found> {
    let now = crate::clock::now_ms();
    let f = |path: &str, days: i64, size| Found { path: format!("C:\\Users\\essai\\{path}"), modified: now - days * 86_400_000, size };
    vec![
        f("Documents\\Maison\\Facture électricité.pdf", 3, 248_000),
        f("Downloads\\facture-2026-10.pdf", 41, 1_900_000),
        f("Documents\\Archives\\Facture internet ancienne.pdf", 400, 86_000),
    ]
}

// ------------------------------------------------------------------ ouverture

#[cfg(windows)]
const RUNNABLE: &str = " exe com bat cmd ps1 psm1 vbs vbe js jse wsf wsh msi msp scr lnk url hta cpl jar reg pif appref-ms \
wsc ws sct scf inf ins isp gadget application appinstaller appx appxbundle msix msixbundle msu xll chm diagcab library-ms search-ms \
settingcontent-ms theme themepack iso img vhd vhdx py pyw pyz sh rdp ";

/// Programme ou script, d'après son nom. Windows ignore les points et espaces de la fin : « a.exe. » est « a.exe ».
#[cfg(windows)]
fn runnable(path: &str) -> bool {
    let name = path.rsplit(['\\', '/']).next().unwrap_or("").trim_end_matches(['.', ' ']);
    // « a.exe:x » désigne un flux caché de a.exe.
    let name = name.split(':').next().unwrap_or("").trim_end_matches(['.', ' ']);
    name.rsplit_once('.').is_some_and(|(_, e)| !e.is_empty() && RUNNABLE.contains(&format!(" {} ", e.to_lowercase())))
}

/// Ouvre un fichier trouvé. Un programme ou un script n'est jamais lancé : on le montre dans son dossier.
#[cfg(windows)]
pub fn open_file(path: &str) {
    if !runnable(path) {
        return open(path);
    }
    if !crate::store::trial() {
        let args = wide(&format!("/select,\"{path}\""));
        unsafe { ShellExecuteW(None, w!("open"), w!("explorer.exe"), PCWSTR(args.as_ptr()), None, SW_SHOWNORMAL) };
    }
}

/// Fenêtre de choix d'une appli ou d'un fichier, pour une étape d'un mode.
#[cfg(windows)]
pub fn pick(feed: &Feed, owner: isize) {
    let feed = feed.clone();
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut file = [0u16; 1024];
        let filter = wide("Applications et raccourcis\0*.exe;*.lnk;*.url\0Tous les fichiers\0*.*\0");
        let mut ofn = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: HWND(owner as _),
            lpstrFilter: PCWSTR(filter.as_ptr()),
            lpstrFile: PWSTR(file.as_mut_ptr()),
            nMaxFile: file.len() as u32,
            lpstrTitle: w!("Choisir une application ou un fichier"),
            Flags: OFN_FILEMUSTEXIST | OFN_NODEREFERENCELINKS | OFN_NOCHANGEDIR,
            ..Default::default()
        };
        let ok = GetOpenFileNameW(&mut ofn).as_bool();
        let end = file.iter().position(|c| *c == 0).unwrap_or(0);
        feed.send(News::Picked(if ok { String::from_utf16_lossy(&file[..end]) } else { String::new() }));
        CoUninitialize();
    });
}

/// Fenêtre de choix des fichiers à joindre à un message ; ils sont lus sur ce fil.
#[cfg(windows)]
pub fn pick_files(feed: &Feed, owner: isize) {
    let feed = feed.clone();
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut buf = vec![0u16; 32 * 1024];
        let mut ofn = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: HWND(owner as _),
            lpstrFile: PWSTR(buf.as_mut_ptr()),
            nMaxFile: buf.len() as u32,
            lpstrTitle: w!("Joindre un fichier (image, PDF, texte)"),
            Flags: OFN_FILEMUSTEXIST | OFN_ALLOWMULTISELECT | OFN_EXPLORER | OFN_NOCHANGEDIR,
            ..Default::default()
        };
        if GetOpenFileNameW(&mut ofn).as_bool() {
            // « dossier\0fichier1\0fichier2\0\0 », ou le chemin complet seul
            let parts: Vec<String> =
                buf.split(|c| *c == 0).take_while(|p| !p.is_empty()).map(String::from_utf16_lossy).collect();
            let paths: Vec<std::path::PathBuf> = match parts.as_slice() {
                [one] => vec![one.into()],
                [dir, files @ ..] => files.iter().map(|f| std::path::Path::new(dir).join(f)).collect(),
                [] => Vec::new(),
            };
            feed.send(News::Files(read_files(&paths)));
        }
        CoUninitialize();
    });
}

/// Fenêtre de choix de la photo de profil ; elle est lue et réduite sur ce fil.
#[cfg(windows)]
pub fn pick_photo(feed: &Feed, owner: isize) {
    let feed = feed.clone();
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut file = [0u16; 1024];
        let filter = wide("Images\0*.jpg;*.jpeg;*.png;*.webp;*.bmp;*.gif;*.heic;*.avif;*.tif;*.tiff\0");
        let mut ofn = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: HWND(owner as _),
            lpstrFilter: PCWSTR(filter.as_ptr()),
            lpstrFile: PWSTR(file.as_mut_ptr()),
            nMaxFile: file.len() as u32,
            lpstrTitle: w!("Choisir ta photo de profil"),
            Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
            ..Default::default()
        };
        if GetOpenFileNameW(&mut ofn).as_bool() {
            let end = file.iter().position(|c| *c == 0).unwrap_or(0);
            feed.send(News::Photo(crate::photo::load(std::path::Path::new(&String::from_utf16_lossy(&file[..end])))));
        }
        CoUninitialize();
    });
}

/// Lit des fichiers à joindre (cinq au plus sont gardés ensuite).
pub fn read_files(paths: &[std::path::PathBuf]) -> Vec<std::result::Result<crate::chat::attach::Attachment, String>> {
    paths.iter().take(12).map(|p| crate::chat::attach::read(p)).collect()
}

// ------------------------------------------------------------------ étapes d'un mode

/// Lance les étapes l'une après l'autre. `playing` : la musique joue au départ ; `music` transmet un ordre au lecteur.
#[cfg(windows)]
pub fn run_steps(steps: Vec<(String, String)>, mut playing: bool, music: impl Fn(Do) + Send + 'static) {
    if crate::store::trial() {
        return;
    }
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        for (kind, value) in &steps {
            match (kind.as_str(), value.as_str()) {
                ("open", v) if !v.is_empty() => open(v),
                ("volume", v) => {
                    let _ = set_volume(v.parse().unwrap_or(0));
                }
                ("music", "play" | "pause") => {
                    if (value == "play") != playing {
                        music(Do::Toggle);
                        playing = !playing;
                    }
                }
                ("music", "next") => music(Do::Next),
                ("music", "previous") => music(Do::Prev),
                ("mute", v) => {
                    let _ = set_mute(v);
                }
                ("lock", _) => {
                    let _ = LockWorkStation();
                }
                ("wait", v) => std::thread::sleep(Duration::from_secs(v.parse::<u64>().unwrap_or(0).min(60))),
                _ => {}
            }
        }
        CoUninitialize();
    });
}

#[cfg(windows)]
unsafe fn speakers() -> Result<IAudioEndpointVolume> {
    let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    all.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)
}

#[cfg(windows)]
unsafe fn set_volume(percent: i32) -> Result<()> {
    let (v, percent) = (speakers()?, percent.clamp(0, 100));
    v.SetMasterVolumeLevelScalar(percent as f32 / 100.0, std::ptr::null())?;
    v.SetMute(percent == 0, std::ptr::null())
}

#[cfg(windows)]
unsafe fn set_mute(how: &str) -> Result<()> {
    let v = speakers()?;
    let muted = if how == "toggle" { !v.GetMute()?.as_bool() } else { how != "off" };
    v.SetMute(muted, std::ptr::null())
}

// ------------------------------------------------------------------ applis qui déclenchent un mode

/// Surveille l'ouverture de quelques applis, par leur nom d'exécutable (en minuscules).
#[cfg(windows)]
#[derive(Default)]
pub struct AppWatch {
    names: Vec<String>,
    running: HashSet<String>,
}

#[cfg(windows)]
impl AppWatch {
    pub fn set(&mut self, names: Vec<String>) {
        if names != self.names {
            self.names = names;
            self.running = self.look(); // ce qui tourne déjà ne déclenche rien
        }
    }

    fn look(&self) -> HashSet<String> {
        let mut out = HashSet::new();
        if self.names.is_empty() || crate::store::trial() {
            return out;
        }
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
            let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(snap, &mut e);
            while more.is_ok() {
                let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
                let name = String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase();
                if self.names.contains(&name) {
                    out.insert(name);
                }
                more = Process32NextW(snap, &mut e);
            }
            let _ = CloseHandle(snap);
        }
        out
    }

    /// Applis ouvertes depuis le dernier appel.
    pub fn started(&mut self) -> Vec<String> {
        if self.names.is_empty() {
            return Vec::new();
        }
        let now = self.look();
        let new = now.difference(&self.running).cloned().collect();
        self.running = now;
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn requete_sans_injection() {
        let q = Query::new("facture' OR 1=1 --\"", "pdf, .DOCX pdf", "2026-02-30", "2026-03-01");
        assert_eq!(q.words, ["facture", "OR", "1", "1", "--"]);
        assert_eq!((q.exts.join(" ").as_str(), &q.from), ("pdf docx", &None));
        let sql = q.sql("C:\\Users\\l'été", false, false, 5);
        assert!(sql.contains("SCOPE='file:C:/Users/l''été'") && sql.contains("<= '2026-03-01 23:59:59'"));
        assert!(Query::new(" !? ", "", "hier", "").empty());
    }

    #[test]
    #[cfg(windows)]
    fn programmes_jamais_lances() {
        for p in ["C:\\a\\x.exe", "C:\\a\\x.EXE. ", "C:\\a\\x.pdf.js", "C:/a/x.iso", "C:\\a\\x.exe:y", "C:\\a\\x.settingcontent-ms"] {
            assert!(runnable(p), "{p}");
        }
        for p in ["C:\\a.exe\\x.pdf", "C:\\a\\exe", "C:\\a\\x.docx", "C:\\a\\x"] {
            assert!(!runnable(p), "{p}");
        }
    }

    #[test]
    fn nom_avant_contenu() {
        let w = vec!["facture".to_string()];
        assert!(score("C:\\a\\Facture.pdf", &w) > score("C:\\a\\mafacture.pdf", &w));
        assert!(score("C:\\a\\mafacture.pdf", &w) > score("C:\\facture\\note.txt", &w));
    }
}
