//! Time zone, region and language of the installed macOS: what can be chosen, and the guess that is already made
//! when the page opens. The guess uses only what is on this PC (another system's time zone, its own clock against the
//! time it already asked the network for, the keyboard layout): no server is asked where the PC is. The engine writes the choice (anathema-rootapply, region.rs; the tables are shared).

const CITIES: &str = include_str!("cities.tsv");
const ZONES: &str = include_str!("../../../../../crates/anathema-rootapply/data/zones.tsv");
const COUNTRIES: &str = include_str!("../../../../../crates/anathema-rootapply/data/countries.tsv");
const LANGUAGES: &str = include_str!("../../../../../crates/anathema-rootapply/data/languages.tsv");
const KEYBOARDS: &str = include_str!("../assets/keyboard-regions.tsv");
const ALIASES: &str = include_str!("../assets/zone-aliases.tsv");
const WINDOWS: &str = include_str!("../assets/windows-zones.tsv");

fn rows(table: &'static str) -> impl Iterator<Item = Vec<&'static str>> {
    table.lines().filter(|l| !l.is_empty() && !l.starts_with('#')).map(|l| l.trim_end_matches('\r').split('\t').collect())
}

/// What goes to the engine: "Europe/Berlin", "DE", "de".
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct RegionChoice {
    pub zone: String,
    pub country: String,
    pub language: String,
}

/// One line of a list to choose from.
#[derive(Clone, Debug)]
pub struct Entry {
    pub id: &'static str,
    /// a city that keeps the zone's time without being its name ("Seattle")
    pub city: Option<&'static str>,
    pub name: String,
    /// what typing searches besides the name
    pub also: String,
}

pub fn country_name(code: &str) -> &'static str {
    rows(COUNTRIES).find(|r| r[0] == code).map_or("", |r| r[1])
}

pub fn language_name(tag: &str) -> &'static str {
    rows(LANGUAGES).find(|r| r[0] == tag).map_or("", |r| r[1])
}

/// What the region brings with it, in words.
pub fn units_line(code: &str) -> String {
    let row = rows(COUNTRIES).find(|r| r[0] == code);
    let temperature = if row.as_ref().is_some_and(|r| r[2] == "F") { "Fahrenheit" } else { "Celsius" };
    let distance = if row.as_ref().is_some_and(|r| r[3] != "metric") { "miles" } else { "kilometers" };
    format!("Temperature in {temperature}, distances in {distance}.")
}

fn city(zone: &str) -> String {
    zone.rsplit('/').next().unwrap_or(zone).replace('_', " ")
}

/// The country a zone is in; none for "UTC".
pub fn country_of(zone: &str) -> Option<&'static str> {
    rows(ZONES).find(|r| r[0] == zone).map(|r| r[1])
}

/// "New York, United States"
pub fn zone_name(zone: &str) -> String {
    match country_name(country_of(zone).unwrap_or("")) {
        "" => city(zone),
        country => format!("{}, {country}", city(zone)),
    }
}

/// "Seattle, United States"
fn place_name(place: &str, zone: &str) -> String {
    match country_name(country_of(zone).unwrap_or("")) {
        "" => place.to_string(),
        country => format!("{place}, {country}"),
    }
}

/// How well known an entry is: the smaller, the earlier; a place that is not on the list of cities last.
fn fame(e: &Entry) -> usize {
    let own = city(e.id);
    let place = e.city.unwrap_or(&own);
    rows(CITIES).position(|r| r[0] == place && r[1] == e.id).unwrap_or(usize::MAX)
}

/// Every time zone, by city, and the big cities that have none of their own.
pub fn zones() -> Vec<Entry> {
    let mut all: Vec<Entry> = rows(ZONES).map(|r| Entry { id: r[0], city: None, name: zone_name(r[0]), also: r[0].replace('_', " ") }).collect();
    all.extend(rows(CITIES).filter(|r| city(r[1]) != r[0]).map(|r| Entry { id: r[1], city: Some(r[0]), name: place_name(r[0], r[1]), also: String::new() }));
    all.push(Entry { id: "UTC", city: None, name: "UTC".into(), also: "GMT universal".into() });
    all.sort_by(|a, b| a.name.cmp(&b.name));
    all
}

pub fn countries() -> Vec<Entry> {
    rows(COUNTRIES).map(|r| Entry { id: r[0], city: None, name: r[1].into(), also: r[0].into() }).collect()
}

pub fn languages() -> Vec<Entry> {
    rows(LANGUAGES).map(|r| Entry { id: r[0], city: None, name: r[1].into(), also: r[2].into() }).collect()
}

/// Whether what was typed starts a word of the entry ("new york", "york", "germ").
pub fn matches(e: &Entry, typed: &str) -> bool {
    let typed = typed.trim().to_lowercase();
    typed.is_empty()
        || [&e.name, &e.also].iter().any(|s| {
            let s = s.to_lowercase();
            s.char_indices().any(|(i, c)| c.is_alphanumeric() && (i == 0 || !s[..i].chars().next_back().unwrap().is_alphanumeric()) && s[i..].starts_with(&typed))
        })
}

/// The zone another system of this PC uses, as a zone in the list. Linux names it as the list does (or by an older
/// name); Windows has names of its own that stand for several places, of which the keyboard's country picks one.
fn resolve(found: &str, keyboard_country: &str) -> Option<&'static str> {
    if let Some(r) = rows(ZONES).find(|r| r[0] == found) {
        return Some(r[0]);
    }
    if let Some(r) = rows(ALIASES).find(|r| r[0] == found) {
        return Some(r[1]);
    }
    let windows = rows(WINDOWS).find(|r| r[0] == found)?;
    let mut list = windows[1].split(' ');
    let usual = list.clone().next()?;
    Some(list.find(|z| country_of(z) == Some(keyboard_country)).unwrap_or(usual))
}

/// What the PC says about where it is.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clues<'a> {
    /// the time zone another system on this PC was set to, as that system names it
    pub other: Option<&'a str>,
    /// how far the PC's own clock is from the network's time, in minutes: a clock kept on local time (Windows does
    /// that) is this far from UTC. Zero says nothing: the clock runs on UTC, or the network was never asked.
    pub clock: Option<i32>,
}

/// Minutes ahead of UTC in `zone` at `at`, daylight saving included.
pub fn offset(zone: &str, at: jiff::Timestamp) -> Option<i32> {
    Some(jiff::tz::TimeZone::get(zone).ok()?.to_offset(at).seconds() / 60)
}

/// What the PC's clock says about its offset from UTC: `rtc` is the clock read as UTC, `real` the network's time.
/// Zones are whole quarter hours apart; anything else is a clock that is simply wrong.
pub fn clock_offset(rtc: i64, real: i64) -> Option<i32> {
    let seconds = rtc - real;
    let quarters = (seconds + 450).div_euclid(900);
    ((seconds - quarters * 900).abs() <= 300 && (-48..=56).contains(&quarters) && quarters != 0).then_some((quarters * 15) as i32)
}

/// "2:15 PM" or "14:15": what a clock in `zone` shows now.
pub fn time_in(zone: &str, country: &str, at: jiff::Timestamp) -> Option<String> {
    let t = at.to_zoned(jiff::tz::TimeZone::get(zone).ok()?);
    Some(if ["US", "CA", "AU", "NZ", "IN", "PH"].contains(&country) {
        format!("{}:{:02} {}", (t.hour() + 11) % 12 + 1, t.minute(), if t.hour() < 12 { "AM" } else { "PM" })
    } else {
        format!("{}:{:02}", t.hour(), t.minute())
    })
}

pub fn city_of(zone: &str) -> String {
    city(zone)
}

/// Puts the places where it is as late as the PC's clock says first: known cities before the rest, and among each the
/// keyboard's country first. Returns how many of those there are.
pub fn by_clock(list: &mut [&Entry], clock: i32, keyboard_country: &str, at: jiff::Timestamp) -> usize {
    let there = matching(clock, keyboard_country, at);
    list.sort_by_cached_key(|e| {
        if !there.contains(&e.id) {
            return (2, false, 0);
        }
        let fame = fame(e);
        (u8::from(fame == usize::MAX), country_of(e.id) != Some(keyboard_country), fame)
    });
    list.iter().filter(|e| there.contains(&e.id)).count()
}

/// The zones where it is as late as the PC's clock says, the keyboard's country first.
pub fn matching(clock: i32, keyboard_country: &str, at: jiff::Timestamp) -> Vec<&'static str> {
    let mut found: Vec<_> = rows(ZONES).filter(|r| offset(r[0], at) == Some(clock)).collect();
    found.sort_by_key(|r| r[1] != keyboard_country);
    found.into_iter().map(|r| r[0]).collect()
}

/// The clock and a national keyboard together: sure only if every place of that country which matches the clock keeps
/// the same time the whole year. A U.S. layout is used all over the world, so it is no second witness.
fn of_clock(clock: i32, keyboard_country: &str, at: jiff::Timestamp) -> Option<&'static str> {
    if keyboard_country == "US" {
        return None;
    }
    // both halves of a year, so that two places which differ only in daylight saving are told apart
    let halves = |z: &str| ["2027-01-15T12:00:00Z", "2027-07-15T12:00:00Z"].map(|d| offset(z, d.parse().expect("a date")));
    let found: Vec<_> = matching(clock, keyboard_country, at).into_iter().filter(|z| country_of(z) == Some(keyboard_country)).collect();
    let first = *found.first()?;
    found.iter().all(|z| halves(z) == halves(first)).then_some(())?;
    let main = rows(COUNTRIES).find(|r| r[0] == keyboard_country).map(|r| r[4]);
    Some(found.iter().copied().find(|z| Some(*z) == main).unwrap_or(first))
}

/// The keyboard's language and country: weak hints, good enough for those two, not for the time zone.
pub fn of_keyboard(keyboard: &str) -> (&'static str, &'static str) {
    rows(KEYBOARDS).find(|r| r[0] == keyboard).map_or(("en", "US"), |r| (r[1], r[2]))
}

/// The choice already made when the page opens. The zone is left empty unless the PC gives a sure answer: a person
/// overlooks a filled-in field, and then the clock and the weather are those of somewhere else.
pub fn guess(keyboard: &str, clues: Clues, at: jiff::Timestamp) -> RegionChoice {
    let (language, country) = of_keyboard(keyboard);
    // Windows says "UTC" when nobody set it
    let found = clues.other.and_then(|z| resolve(z, country)).filter(|z| *z != "UTC");
    let zone = match (found, clues.clock) {
        // the other system and the clock disagree: a setting nobody looked at
        (Some(z), Some(clock)) if offset(z, at) != Some(clock) => None,
        (Some(z), _) => Some(z),
        (None, Some(clock)) => of_clock(clock, country, at),
        (None, None) => None,
    };
    let country = zone.and_then(country_of).unwrap_or(country);
    RegionChoice { zone: zone.unwrap_or("").into(), country: country.into(), language: language.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-26 21:15 UTC: daylight saving north of the equator is off, south of it on
    fn winter() -> jiff::Timestamp {
        "2026-12-26T21:15:00Z".parse().unwrap()
    }

    fn summer() -> jiff::Timestamp {
        "2027-07-01T12:00:00Z".parse().unwrap()
    }

    fn g(keyboard: &str, other: Option<&str>, clock: Option<i32>) -> (String, String, String) {
        let r = guess(keyboard, Clues { other, clock }, winter());
        (r.zone, r.country, r.language)
    }

    fn s(a: &str, b: &str, c: &str) -> (String, String, String) {
        (a.into(), b.into(), c.into())
    }

    #[test]
    fn a_keyboard_alone_chooses_no_time_zone() {
        assert_eq!(g("us", None, None), s("", "US", "en"));
        assert_eq!(g("de", None, None), s("", "DE", "de"));
        assert_eq!(g("nobody", None, None), s("", "US", "en"));
    }

    #[test]
    fn another_system_on_the_pc_says_where_it_is() {
        // Linux, and a Linux that still has an older name
        assert_eq!(g("us", Some("Australia/Melbourne"), None), s("Australia/Melbourne", "AU", "en"));
        assert_eq!(g("us", Some("Asia/Calcutta"), None), s("Asia/Kolkata", "IN", "en"));
        // Windows: one name for several places, and its clock on local time agrees
        assert_eq!(g("us", Some("Pacific Standard Time"), Some(-480)), s("America/Los_Angeles", "US", "en"));
        assert_eq!(g("nl", Some("W. Europe Standard Time"), Some(60)), s("Europe/Amsterdam", "NL", "nl"));
        // nothing useful
        assert_eq!(g("fr", Some("UTC"), None), s("", "FR", "fr"));
        assert_eq!(g("fr", Some("Mars/Olympus"), None), s("", "FR", "fr"));
    }

    #[test]
    fn a_setting_the_clock_contradicts_is_not_taken() {
        // Windows as it left the factory (Pacific), its clock set by the owner in Denver
        assert_eq!(g("us", Some("Pacific Standard Time"), Some(-420)), s("", "US", "en"));
    }

    #[test]
    fn what_a_pc_can_say() {
        // clock in UTC (Linux keeps it so) with its own setting: the setting is taken
        assert_eq!(g("us", Some("America/Denver"), None).0, "America/Denver");
        // Windows' setting and its clock, Arizona and India
        assert_eq!(g("us", Some("US Mountain Standard Time"), Some(-420)).0, "America/Phoenix");
        assert_eq!(g("us", Some("India Standard Time"), Some(330)).0, "Asia/Kolkata");
        // Linux's setting with a clock on local time that agrees
        assert_eq!(g("us", Some("America/Phoenix"), Some(-420)).0, "America/Phoenix");
        // a clock that is wrong by some minutes or days says nothing, and nor does a PC with no network
        assert_eq!(clock_offset(1_798_000_000 - 7 * 3600 + 420, 1_798_000_000), None);
        assert_eq!(g("us", None, None).0, "");
        assert_eq!(g("us", Some("America/Denver"), None).0, "America/Denver");
    }

    #[test]
    fn the_clock_with_a_national_keyboard() {
        assert_eq!(g("de", None, Some(60)), s("Europe/Berlin", "DE", "de"));
        assert_eq!(g("br", None, Some(-180)), s("America/Sao_Paulo", "BR", "pt-BR"));
        // a U.S. keyboard is anywhere
        assert_eq!(g("us", None, Some(-420)), s("", "US", "en"));
        // the clock of another country than the keyboard's
        assert_eq!(g("de", None, Some(-300)), s("", "DE", "de"));
    }

    #[test]
    fn the_clock_is_read_in_quarter_hours() {
        let real = 1_798_000_000;
        assert_eq!(clock_offset(real - 7 * 3600 + 40, real), Some(-420));
        assert_eq!(clock_offset(real + 19800 - 100, real), Some(330), "India");
        assert_eq!(clock_offset(real + 20700, real), Some(345), "Nepal");
        assert_eq!(clock_offset(real + 34200, real), Some(570), "Adelaide in winter time");
        assert_eq!(clock_offset(real + 3, real), None, "UTC, or no network");
        assert_eq!(clock_offset(real + 3600 + 420, real), None, "a clock that is wrong");
        assert_eq!(clock_offset(real - 400 * 86400, real), None, "an empty battery");
        assert!(matching(330, "IN", winter()).starts_with(&["Asia/Kolkata"]));
    }

    /// Names of the list's entries, the places with `clock`'s time first.
    fn listed(keyboard_country: &str, clock: i32, at: jiff::Timestamp) -> (Vec<String>, usize) {
        let all = zones();
        let mut list: Vec<_> = all.iter().collect();
        let n = by_clock(&mut list, clock, keyboard_country, at);
        (list.iter().map(|e| e.name.clone()).collect(), n)
    }

    #[test]
    fn known_cities_come_first_among_the_places_with_the_clocks_time() {
        let (names, n) = listed("US", -420, winter());
        assert_eq!(names[..3], ["Denver, United States", "Phoenix, United States", "Salt Lake City, United States"], "{:?}", &names[..n]);
        let at = |name: &str| names.iter().position(|x| x.starts_with(name)).unwrap();
        assert!(at("Albuquerque") < at("Boise") && at("Boise") < at("Cambridge Bay") && at("Cambridge Bay") < n, "{:?}", &names[..n]);
        assert!(at("New York") >= n);
        // Arizona keeps winter time: in summer it is as late there as in Los Angeles, and Denver is an hour ahead
        let (names, n) = listed("US", -420, summer());
        assert!(names[..n].contains(&"Phoenix, United States".to_string()) && names[..n].contains(&"Seattle, United States".to_string()));
        assert!(!names[..n].contains(&"Denver, United States".to_string()), "{:?}", &names[..n]);
        // half and three quarter hours
        for (clock, first) in [(330, "Delhi, India"), (345, "Kathmandu, Nepal"), (570, "Adelaide, Australia"), (-210, "St Johns, Canada")] {
            let at = if clock == 570 { summer() } else { winter() };
            assert_eq!(listed("US", clock, at).0[0], first, "{clock}");
        }
        // a clock that says nothing orders nothing
        assert_eq!(listed("US", 17, winter()).1, 0);
    }

    #[test]
    fn big_cities_lead_to_their_zone() {
        let all = zones();
        for (typed, zone) in [("Seattle", "America/Los_Angeles"), ("Boston", "America/New_York"), ("San Francisco", "America/Los_Angeles"), ("Munich", "Europe/Berlin")] {
            let found: Vec<_> = all.iter().filter(|e| matches(e, typed)).collect();
            assert_eq!(found.len(), 1, "{typed}");
            assert_eq!((found[0].id, found[0].city), (zone, Some(typed)));
        }
        // every city's zone exists, and none is listed twice
        let mut seen = std::collections::HashSet::new();
        for r in rows(CITIES) {
            assert!(country_of(r[1]).is_some(), "{}", r[0]);
            assert!(seen.insert(r[0]), "{}", r[0]);
        }
        for e in &all {
            assert!(all.iter().filter(|o| o.name == e.name).count() == 1, "{}", e.name);
        }
    }

    #[test]
    fn daylight_saving_is_counted() {
        assert_eq!(offset("America/Denver", winter()), Some(-420));
        assert_eq!(offset("America/Denver", summer()), Some(-360));
        assert_eq!(offset("America/Phoenix", summer()), Some(-420));
        assert_eq!(time_in("America/Denver", "US", winter()).as_deref(), Some("2:15 PM"));
        assert_eq!(time_in("Europe/Berlin", "DE", winter()).as_deref(), Some("22:15"));
        // every zone on the list has its rules compiled in
        for r in rows(ZONES) {
            assert!(offset(r[0], winter()).is_some(), "{}", r[0]);
        }
    }

    #[test]
    fn every_layout_has_a_suggestion_in_the_lists() {
        for l in crate::keymap::layouts() {
            let r = rows(KEYBOARDS).find(|r| r[0] == l.id).unwrap_or_else(|| panic!("{} has no language and country", l.id));
            assert!(!language_name(r[1]).is_empty() && !country_name(r[2]).is_empty(), "{r:?}");
        }
        for r in rows(WINDOWS).chain(rows(ALIASES)) {
            for z in r[1].split(' ') {
                assert!(z == "UTC" || country_of(z).is_some(), "{z}");
            }
        }
    }

    #[test]
    fn the_lists_are_searched_by_any_word() {
        let all = zones();
        let find = |t: &str| all.iter().filter(|e| matches(e, t)).map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(find("new york"), ["America/New_York"]);
        assert!(find("york").contains(&"America/New_York"));
        assert!(find("germany").contains(&"Europe/Berlin"));
        assert!(find("ermany").is_empty());
        assert!(languages().iter().any(|e| matches(e, "deu")));
    }
}
