//! Heure locale et formats de dates en français.

use std::time::{SystemTime, UNIX_EPOCH};

pub const DAY_MS: i64 = 86_400_000;

/// Date et heure locales.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Local {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    /// 0 = dimanche
    pub weekday: u32,
    pub hour: u32,
    pub min: u32,
}

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

#[cfg(windows)]
pub fn local(ms: i64) -> Local {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let ticks = ((ms + 11_644_473_600_000) * 10_000) as u64;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut t) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&ft, &mut utc);
        let _ = SystemTimeToTzSpecificLocalTime(None, &utc, &mut t);
    }
    Local {
        year: t.wYear as i32,
        month: t.wMonth as u32,
        day: t.wDay as u32,
        weekday: t.wDayOfWeek as u32,
        hour: t.wHour as u32,
        min: t.wMinute as u32,
    }
}

/// Heure locale vers horodatage ; `None` si la date n'existe pas (31 février).
#[cfg(windows)]
pub fn from_local(year: i32, month: u32, day: u32, hour: u32, min: u32) -> Option<i64> {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};
    if day == 0 || day > month_days(year, month) || hour > 23 || min > 59 || !(1970..=9999).contains(&year) {
        return None;
    }
    let l = SYSTEMTIME {
        wYear: year as u16,
        wMonth: month as u16,
        wDay: day as u16,
        wHour: hour as u16,
        wMinute: min as u16,
        ..Default::default()
    };
    let (mut utc, mut ft) = (SYSTEMTIME::default(), FILETIME::default());
    unsafe {
        TzSpecificLocalTimeToSystemTime(None, &l, &mut utc).ok()?;
        SystemTimeToFileTime(&utc, &mut ft).ok()?;
    }
    let ticks = (ft.dwHighDateTime as i64) << 32 | ft.dwLowDateTime as i64;
    Some(ticks / 10_000 - 11_644_473_600_000)
}

#[cfg(target_os = "linux")]
#[repr(C)]
#[derive(Default)]
struct Tm {
    sec: i32,
    min: i32,
    hour: i32,
    mday: i32,
    mon: i32,
    year: i32,
    wday: i32,
    yday: i32,
    isdst: i32,
    gmtoff: std::ffi::c_long,
    zone: usize,
}

#[cfg(target_os = "linux")]
extern "C" {
    fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm;
    fn mktime(t: *mut Tm) -> i64;
}

#[cfg(target_os = "linux")]
pub fn local(ms: i64) -> Local {
    let (secs, mut t) = (ms.div_euclid(1000), Tm::default());
    unsafe { localtime_r(&secs, &mut t) };
    Local {
        year: t.year + 1900,
        month: (t.mon + 1) as u32,
        day: t.mday as u32,
        weekday: t.wday as u32,
        hour: t.hour as u32,
        min: t.min as u32,
    }
}

/// Heure locale vers horodatage ; `None` si la date n'existe pas (31 février).
#[cfg(target_os = "linux")]
pub fn from_local(year: i32, month: u32, day: u32, hour: u32, min: u32) -> Option<i64> {
    if day == 0 || day > month_days(year, month) || hour > 23 || min > 59 || !(1970..=9999).contains(&year) {
        return None;
    }
    let mut t =
        Tm { year: year - 1900, mon: month as i32 - 1, mday: day as i32, hour: hour as i32, min: min as i32, isdst: -1, ..Default::default() };
    let s = unsafe { mktime(&mut t) };
    (s != -1).then_some(s * 1000)
}

/// Décalage de l'heure locale sur UTC, en minutes.
pub fn offset_min(ms: i64) -> i64 {
    let l = local(ms);
    let wall = day_number(&l) * 1440 + (l.hour * 60 + l.min) as i64;
    wall - ms.div_euclid(60_000)
}

/// « 2026-10-27T16:30 », secondes admises, heure locale ; avec « Z », heure universelle.
pub fn parse_iso(s: &str) -> Option<i64> {
    let s = s.trim();
    let (s, utc) = s.strip_suffix('Z').map_or((s, false), |s| (s, true));
    let (date, time) = s.split_once(['T', ' ']).unwrap_or((s, "00:00"));
    let d: Vec<u32> = date.split('-').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let mut t = time.split(':');
    let (h, m) = (t.next()?.parse().ok()?, t.next()?.parse().ok()?);
    let [year, month, day] = d[..] else { return None };
    let at = from_local(year as i32, month, day, h, m)?;
    Some(if utc { at + offset_min(at) * 60_000 } else { at })
}

/// « 3 févr. 2026 »
pub fn fmt_day(ms: i64) -> String {
    let t = local(ms);
    format!("{} {} {}", t.day, MONTHS_SHORT[(t.month as usize + 11) % 12], t.year)
}

/// Date « AAAA-MM-JJ » qui existe.
pub fn valid_date(s: &str) -> bool {
    let d: Vec<u32> = s.split('-').filter_map(|p| p.parse().ok()).collect();
    s.len() == 10 && d.len() == 3 && (1..=month_days(d[0] as i32, d[1])).contains(&d[2])
}

/// Nombre de jours du mois, 0 si le mois n'existe pas.
pub fn month_days(year: i32, month: u32) -> u32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    }
}

/// Année, mois, jour d'un numéro de jour civil (inverse de `day_number`).
pub fn civil(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    ((yoe + era * 400 + (m <= 2) as i64) as i32, m as u32, (doy - (153 * mp + 2) / 5 + 1) as u32)
}

/// Numéro de jour civil (jours depuis le 1/1/1970), pour compter les jours sans souci de changement d'heure.
pub fn day_number(t: &Local) -> i64 {
    let (y, m) = if t.month <= 2 { (t.year as i64 - 1, t.month as i64 + 9) } else { (t.year as i64, t.month as i64 - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + t.day as i64 - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

const DAYS: [&str; 7] = ["dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi"];
const MONTHS: [&str; 12] = [
    "janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre",
];
const MONTHS_SHORT: [&str; 12] =
    ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];

/// « décembre 2026 »
pub fn fmt_month(year: i32, month: u32) -> String {
    format!("{} {year}", MONTHS[(month as usize + 11) % 12])
}

/// « 14:05 »
pub fn fmt_time(ms: i64) -> String {
    let t = local(ms);
    format!("{:02}:{:02}", t.hour, t.min)
}

/// « samedi 12 décembre »
pub fn fmt_date(ms: i64) -> String {
    let t = local(ms);
    format!("{} {} {}", DAYS[t.weekday as usize % 7], t.day, MONTHS[(t.month as usize + 11) % 12])
}

/// « demain 09:00 », « lundi 14:00 », « mar. 3 févr. 08:30 »
pub fn fmt_when(ms: i64, now: i64) -> String {
    let t = local(ms);
    let days = day_number(&t) - day_number(&local(now));
    let time = fmt_time(ms);
    match days {
        0 => format!("aujourd'hui {time}"),
        1 => format!("demain {time}"),
        -1 => format!("hier {time}"),
        2..=6 => format!("{} {time}", DAYS[t.weekday as usize % 7]),
        _ => {
            let short: String = DAYS[t.weekday as usize % 7].chars().take(3).collect();
            format!("{short}. {} {} {time}", t.day, MONTHS_SHORT[(t.month as usize + 11) % 12])
        }
    }
}

/// « dans 5 min », « dans 2 h 05 »
pub fn fmt_in(ms: i64) -> String {
    if ms <= 0 {
        return "maintenant".into();
    }
    let m = (ms + 59_999) / 60_000;
    if m < 60 {
        return format!("dans {m} min");
    }
    let (h, r) = (m / 60, m % 60);
    if h < 24 {
        return if r > 0 { format!("dans {h} h {r:02}") } else { format!("dans {h} h") };
    }
    format!("dans {} j", (h as f64 / 24.0).round())
}

/// « à l'instant », « il y a 12 min », « il y a 3 h », « 9 déc. »
pub fn fmt_rel(ms: i64, now: i64) -> String {
    let s = (now - ms) / 1000;
    match s {
        i64::MIN..60 => "à l'instant".into(),
        60..3600 => format!("il y a {} min", s / 60),
        3600..86_400 => format!("il y a {} h", s / 3600),
        _ => {
            let t = local(ms);
            format!("{} {}", t.day, MONTHS_SHORT[(t.month as usize + 11) % 12])
        }
    }
}

/// Minuit suivant (début du jour suivant), en ms.
pub fn end_of_day(now: i64) -> i64 {
    // On avance minute par minute près de minuit : juste même les jours de changement d'heure.
    let t = local(now);
    let today = day_number(&t);
    let mut ms = now - now.rem_euclid(60_000) + ((23 - t.hour as i64).max(0) * 60 + 58 - t.min as i64).max(0) * 60_000;
    ms -= 2 * 3_600_000;
    while ms <= now || day_number(&local(ms)) <= today {
        ms += 60_000;
    }
    ms
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durees_restantes() {
        assert_eq!(fmt_in(0), "maintenant");
        assert_eq!(fmt_in(61_000), "dans 2 min");
        assert_eq!(fmt_in(3_600_000), "dans 1 h");
        assert_eq!(fmt_in(2 * 3_600_000 + 5 * 60_000), "dans 2 h 05");
        assert_eq!(fmt_in(49 * 3_600_000), "dans 2 j");
    }

    #[test]
    fn jours() {
        let d = |year, month, day| day_number(&Local { year, month, day, weekday: 0, hour: 0, min: 0 });
        assert_eq!(d(1970, 1, 1), 0);
        assert_eq!(d(2026, 12, 12) - d(2026, 2, 28), 287);
        for n in (-800..40_000).step_by(37) {
            let (year, month, day) = civil(n);
            assert_eq!(d(year, month, day), n);
        }
        let now = now_ms();
        let l = local(now);
        assert_eq!(from_local(l.year, l.month, l.day, l.hour, l.min), Some(now - now % 60_000));
        assert_eq!(from_local(2026, 2, 29, 12, 0), None);
        assert!(fmt_when(now, now).starts_with("aujourd'hui "));
    }

    #[test]
    fn minuit() {
        let now = now_ms();
        let end = end_of_day(now);
        let t = local(end);
        assert!(end > now && end - now <= 26 * 3_600_000);
        assert_eq!((t.hour, t.min), (0, 0));
    }
}
