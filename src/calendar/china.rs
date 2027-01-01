//! China's lunar dates and public holiday arrangements (节假日与调休), shown in
//! the Calendar tab when `[calendar] china` is on.
//!
//! Lunar dates are worked out here from the bundled solar-to-lunar table.
//! Holiday arrangements for 2024-2027 come from the State Council's notices
//! (https://github.com/NateScarlet/holiday-cn); other years are fetched from
//! that project when the user first opens them and kept in `data`.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use lunar_lite::{SolarDate, solar_to_lunar};
use serde::Deserialize;

use super::dates::Day;
use crate::config::data_dir;
use crate::events::{AppEvent, EventSender};
use crate::kept;
use crate::net::{self, Net};

/// Official arrangements (State Council papers) for these years.
const BUNDLED: &[(&str, &str)] = &[
    ("2024", include_str!("holidays/2024.json")),
    ("2025", include_str!("holidays/2025.json")),
    ("2026", include_str!("holidays/2026.json")),
    ("2027", include_str!("holidays/2027.json")),
];

/// Whether the China calendar is shown.
static ENABLED: AtomicBool = AtomicBool::new(false);
static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static FETCHING: OnceLock<Mutex<HashSet<i32>>> = OnceLock::new();

/// What a day is in China's holiday arrangement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A day off (假).
    Off,
    /// An adjusted working day (班).
    Work,
}

#[derive(Default)]
struct State {
    loaded: bool,
    /// Year -> day -> true when it is a day off, false when it is a working day.
    years: HashMap<i32, HashMap<Day, bool>>,
}

fn state() -> MutexGuard<'static, State> {
    let lock = STATE.get_or_init(|| Mutex::new(State::default()));
    let mut s = lock.lock().unwrap_or_else(|e| e.into_inner());
    if !s.loaded {
        load_into(&mut s);
        s.loaded = true;
    }
    s
}

fn fetching() -> &'static Mutex<HashSet<i32>> {
    FETCHING.get_or_init(|| Mutex::new(HashSet::new()))
}

fn cache_file() -> std::path::PathBuf {
    data_dir().join("holidays-cn.json")
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Follows `[calendar] china`; when turned on, makes sure the current and
/// next year's arrangements are at hand (bundled now, fetched when newer).
pub fn set_enabled(on: bool, tx: Option<&EventSender>) {
    ENABLED.store(on, Ordering::Relaxed);
    if !on {
        return;
    }
    drop(state());
    if let Some(tx) = tx {
        let year = Day::today().year;
        ensure_year(year, tx);
        ensure_year(year + 1, tx);
    }
}

/// Starts fetching `year` in the background unless it is known already or
/// already on its way. The UI is told with `CalendarsChanged` when it arrives.
pub fn ensure_year(year: i32, tx: &EventSender) {
    if !enabled() || !(1900..=2100).contains(&year) {
        return;
    }
    if state().years.contains_key(&year) {
        return;
    }
    if !fetching().lock().unwrap_or_else(|e| e.into_inner()).insert(year) {
        return;
    }
    let tx = tx.clone();
    net::spawn("china-holidays", move || {
        let found = fetch_year(year);
        fetching().lock().unwrap_or_else(|e| e.into_inner()).remove(&year);
        match found {
            Some(days) => {
                let mut s = state();
                s.years.insert(year, days);
                save_cache(&s);
                tx.send(AppEvent::CalendarsChanged);
            }
            None => crate::log::debug(&format!("holiday arrangements for {year} couldn't be read")),
        }
    });
}

fn load_into(s: &mut State) {
    for (year, text) in BUNDLED {
        if let (Ok(year), Some(days)) = (year.parse::<i32>(), parse_year(text)) {
            s.years.insert(year, days);
        }
    }
    let cached: HashMap<String, HashMap<String, bool>> = kept::load(&cache_file());
    for (year, days) in cached {
        let Ok(year) = year.parse::<i32>() else { continue };
        let parsed: HashMap<Day, bool> = days.into_iter().filter_map(|(d, off)| parse_date(&d).map(|day| (day, off))).collect();
        if !parsed.is_empty() {
            s.years.insert(year, parsed);
        }
    }
}

fn save_cache(s: &State) {
    let cache: HashMap<String, HashMap<String, bool>> = s
        .years
        .iter()
        .map(|(year, days)| (year.to_string(), days.iter().map(|(day, off)| (format_date(*day), *off)).collect()))
        .collect();
    if let Err(e) = kept::save(&cache_file(), &cache) {
        crate::log::debug(&format!("keeping the holiday arrangements failed: {e}"));
    }
}

#[derive(Deserialize)]
struct YearFile {
    days: Vec<DayEntry>,
}

#[derive(Deserialize)]
struct DayEntry {
    date: String,
    #[serde(rename = "isOffDay")]
    is_off_day: bool,
}

/// Reads holiday-cn's JSON for one year, as holiday-cn's own schema says:
/// `isOffDay` true is a day off (假), false a working day (班).
fn parse_year(text: &str) -> Option<HashMap<Day, bool>> {
    let file: YearFile = serde_json::from_str(text).ok()?;
    Some(file.days.into_iter().filter_map(|e| parse_date(&e.date).map(|d| (d, e.is_off_day))).collect())
}

fn parse_date(s: &str) -> Option<Day> {
    let mut parts = s.split('-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(Day { year, month, day })
}

fn format_date(d: Day) -> String {
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

fn fetch_year(year: i32) -> Option<HashMap<Day, bool>> {
    let net = Net::new().ok()?;
    // GitHub first, then its CDNs, which are often easier to reach.
    let urls = [
        format!("https://raw.githubusercontent.com/NateScarlet/holiday-cn/master/{year}.json"),
        format!("https://fastly.jsdelivr.net/gh/NateScarlet/holiday-cn@master/{year}.json"),
        format!("https://cdn.jsdelivr.net/gh/NateScarlet/holiday-cn@master/{year}.json"),
    ];
    for url in urls {
        let Ok(Some(bytes)) = net.bytes(&url) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        if let Some(days) = parse_year(&text) {
            if !days.is_empty() {
                return Some(days);
            }
        }
    }
    None
}

/// The lunar day's name under `day`: 初一 .. 三十.
pub fn lunar_text(day: Day) -> Option<&'static str> {
    let solar = SolarDate { year: day.year, month: day.month, day: day.day };
    solar_to_lunar(solar).ok().map(|lunar| lunar.chinese_day_name())
}

/// Whether `day` is a day off (假) or an adjusted working day (班).
pub fn mark(day: Day) -> Option<Mark> {
    let s = state();
    let off = *s.years.get(&day.year)?.get(&day)?;
    Some(if off { Mark::Off } else { Mark::Work })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(year: i32, month: u8, day: u8) -> Day {
        Day { year, month, day }
    }

    #[test]
    fn lunar_day_names_match_known_dates() {
        assert_eq!(lunar_text(d(2024, 2, 10)), Some("初一")); // Chinese New Year
        assert_eq!(lunar_text(d(2024, 2, 9)), Some("三十")); // New Year's Eve
        assert_eq!(lunar_text(d(2025, 1, 29)), Some("初一"));
        assert_eq!(lunar_text(d(2025, 10, 6)), Some("十五")); // Mid-Autumn
        assert_eq!(lunar_text(d(2023, 3, 22)), Some("初一")); // leap second month
    }

    #[test]
    fn bundled_arrangements_mark_days_off_and_make_up_workdays() {
        assert_eq!(mark(d(2026, 1, 1)), Some(Mark::Off));
        assert_eq!(mark(d(2026, 1, 4)), Some(Mark::Work));
        assert_eq!(mark(d(2026, 2, 28)), Some(Mark::Work));
        assert_eq!(mark(d(2025, 9, 28)), Some(Mark::Work));
        assert_eq!(mark(d(2025, 10, 1)), Some(Mark::Off));
        assert_eq!(mark(d(2027, 2, 5)), Some(Mark::Off));
        assert_eq!(mark(d(2027, 2, 14)), Some(Mark::Work));
        assert_eq!(mark(d(2026, 1, 5)), None, "an ordinary day has no mark");
    }

    #[test]
    fn a_year_from_the_service_is_read() {
        let text = r#"{"year":2028,"papers":[],"days":[
            {"name":"元旦","date":"2028-01-01","isOffDay":true},
            {"name":"元旦","date":"2028-01-02","isOffDay":false}
        ]}"#;
        let days = parse_year(text).unwrap();
        assert_eq!(days.len(), 2);
        assert_eq!(days.get(&d(2028, 1, 1)), Some(&true));
        assert_eq!(days.get(&d(2028, 1, 2)), Some(&false));
        assert!(parse_year("not json").is_none());
        assert_eq!(parse_date("2028-1-2"), Some(d(2028, 1, 2)));
        assert_eq!(parse_date("2028-01-02-extra"), None);
    }

    #[test]
    fn every_bundled_file_reads() {
        for (year, text) in BUNDLED {
            let days = parse_year(text).unwrap_or_else(|| panic!("{year}.json is not valid"));
            assert!(!days.is_empty(), "{year} has no days");
            assert!(days.keys().all(|d| d.year.to_string() == *year));
        }
    }
}
