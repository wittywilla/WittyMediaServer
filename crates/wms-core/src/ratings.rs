// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Content ratings as ages: what a certificate from a film, television, game or music
//! board means in years, which countries' certificates are known, and the rating steps
//! parents choose a limit from. The country is passed in, never read from a global.

/// Lowest age a rating stands for, in years, or `None` when it is unknown or not decided.
type Age = Option<u8>;

/// Turns a table's age (below zero: no age) into an age.
const fn age(n: i8) -> Age {
    if n < 0 { None } else { Some(n as u8) }
}

/// The oldest age a plain number can stand for.
const MAX_PLAIN_AGE: u8 = 21;

// Tables. Each gives the age for a key, or -1 for "known, but no age"; `None` for a key it
// does not have.

/// Ages of common certificates, keyed upper case without spaces, dashes or dots.
fn rating_age(key: &str) -> Option<i8> {
    Some(match key {
        "G" => 0,
        "PG" => 10,
        "PG13" => 13,
        "R" => 17,
        "NC17" => 18,
        "NR" => -1,
        "UNRATED" => -1,
        "NOTRATED" => -1,
        "TVY" => 0,
        "TVY7" => 7,
        "TVY7FV" => 7,
        "TVG" => 0,
        "TVPG" => 10,
        "TV14" => 14,
        "TVMA" => 17,
        "U" => 0,
        "UC" => 0,
        "12" => 12,
        "12A" => 12,
        "15" => 15,
        "18" => 18,
        "R18" => 18,
        "FSK0" => 0,
        "FSK6" => 6,
        "FSK12" => 12,
        "FSK16" => 16,
        "FSK18" => 18,
        "0" => 0,
        "6" => 6,
        "16" => 16,
        "14A" => 14,
        "18A" => 18,
        "E" => 0,
        "M" => 15,
        "MA15" => 15,
        "MA15+" => 15,
        "R18+" => 18,
        "X18" => 18,
        "TOUSPUBLICS" => 0,
        "TP" => 0,
        "10" => 10,
        "7" => 7,
        "13" => 13,
        "AL" => 0,
        "ALL" => 0,
        "EC" => 3,
        "E10+" => 10,
        "T" => 13,
        "AO" => 18,
        "EXPLICIT" => 17,
        "CLEAN" => 0,
        "9" => 9,
        "14" => 14,
        _ => return None,
    })
}

/// A country's own certificates, where they differ from or add to the general table.
fn country_age(country: &str, key: &str) -> Option<i8> {
    Some(match country {
        "US" => match key {
            "G" => 0,
            "PG" => 10,
            "PG13" => 13,
            "R" => 17,
            "NC17" => 18,
            "TVY" => 0,
            "TVY7" => 7,
            "TVG" => 0,
            "TVPG" => 10,
            "TV14" => 14,
            "TVMA" => 17,
            _ => return None,
        },
        "GB" => match key {
            "U" => 0,
            "UC" => 0,
            "PG" => 10,
            "12A" => 12,
            "R18" => 18,
            _ => return None,
        },
        "DE" => match key {
            "FSK0" => 0,
            "FSK6" => 6,
            "FSK12" => 12,
            "FSK16" => 16,
            "FSK18" => 18,
            _ => return None,
        },
        "FR" => match key {
            "U" => 0,
            "TP" => 0,
            "TOUSPUBLICS" => 0,
            _ => return None,
        },
        "AU" => match key {
            "E" => 0,
            "G" => 0,
            "PG" => 10,
            "M" => 15,
            "MA15+" => 15,
            "R18+" => 18,
            "X18+" => 18,
            _ => return None,
        },
        "NZ" => match key {
            "G" => 0,
            "PG" => 10,
            "M" => 16,
            "R13" => 13,
            "RP13" => 13,
            "R15" => 15,
            "R16" => 16,
            "RP16" => 16,
            "R18" => 18,
            "RP18" => 18,
            "R" => 18,
            _ => return None,
        },
        "CA" => match key {
            "G" => 0,
            "PG" => 10,
            "14A" => 14,
            "18A" => 18,
            "R" => 18,
            "A" => 18,
            "E" => 0,
            "C" => 0,
            "C8" => 8,
            _ => return None,
        },
        "IE" => match key {
            "G" => 0,
            "PG" => 10,
            "12A" => 12,
            "15A" => 15,
            _ => return None,
        },
        "ES" => match key {
            "A" => 0,
            "APTA" => 0,
            "TP" => 0,
            "X" => 18,
            _ => return None,
        },
        "IT" => match key {
            "T" => 0,
            "VM14" => 14,
            "VM18" => 18,
            _ => return None,
        },
        "BR" => match key {
            "L" => 0,
            "AL" => 0,
            _ => return None,
        },
        "JP" => match key {
            "G" => 0,
            "PG12" => 12,
            "R15+" => 15,
            "R18+" => 18,
            _ => return None,
        },
        "KR" => match key {
            "ALL" => 0,
            _ => return None,
        },
        "SE" => match key {
            "BTL" => 0,
            _ => return None,
        },
        "NO" => match key {
            "A" => 0,
            _ => return None,
        },
        "DK" => match key {
            "A" => 0,
            _ => return None,
        },
        "FI" => match key {
            "S" => 0,
            "K7" => 7,
            "K12" => 12,
            "K16" => 16,
            "K18" => 18,
            _ => return None,
        },
        "IN" => match key {
            "U" => 0,
            "UA" => 12,
            "UA7+" => 7,
            "UA13+" => 13,
            "UA16+" => 16,
            "A" => 18,
            "S" => 18,
            _ => return None,
        },
        "MX" => match key {
            "AA" => 0,
            "A" => 0,
            "B" => 12,
            "B15" => 15,
            "C" => 18,
            "D" => 18,
            _ => return None,
        },
        "NL" => match key {
            "AL" => 0,
            _ => return None,
        },
        "PT" => match key {
            "M3" => 3,
            "M6" => 6,
            "M12" => 12,
            "M14" => 14,
            "M16" => 16,
            "M18" => 18,
            _ => return None,
        },
        _ => return None,
    })
}

/// A games board's ratings. The outer `None` means the board is not one with a table.
fn board_table(board: &str, key: &str) -> Option<Option<i8>> {
    Some(match board {
        "ESRB" => match key {
            "EC" => Some(3),
            "E" => Some(0),
            "KA" => Some(0),
            "E10+" => Some(10),
            "E10" => Some(10),
            "T" => Some(13),
            "M" => Some(17),
            "AO" => Some(18),
            _ => None,
        },
        "CERO" => match key {
            "A" => Some(0),
            "B" => Some(12),
            "C" => Some(15),
            "D" => Some(17),
            "Z" => Some(18),
            _ => None,
        },
        "ACB" => match key {
            "G" => Some(0),
            "PG" => Some(8),
            "M" => Some(15),
            "MA15+" => Some(15),
            "MA15" => Some(15),
            "R18+" => Some(18),
            "R18" => Some(18),
            "RC" => Some(18),
            _ => None,
        },
        "GRAC" => match key {
            "ALL" => Some(0),
            "12" => Some(12),
            "15" => Some(15),
            "18" => Some(18),
            "19" => Some(19),
            "TESTING" => Some(-1),
            _ => None,
        },
        "CLASSIND" => match key {
            "L" => Some(0),
            "AL" => Some(0),
            "10" => Some(10),
            "12" => Some(12),
            "14" => Some(14),
            "16" => Some(16),
            "18" => Some(18),
            _ => None,
        },
        "ELSPA" => match key {
            "3" => Some(3),
            "3+" => Some(3),
            "7" => Some(7),
            "7+" => Some(7),
            "11" => Some(11),
            "11+" => Some(11),
            "15" => Some(15),
            "15+" => Some(15),
            "18" => Some(18),
            "18+" => Some(18),
            "U" => Some(0),
            "PG" => Some(8),
            _ => None,
        },
        _ => return None,
    })
}

/// Film and television boards' names as they are written once spaces and dashes are gone,
/// longest first where one begins another.
const FILM_BOARDS: &[&str] = &["KIJKWIJZER", "NICAM", "BBFC", "MPAA", "MPA", "CNC", "IFCO", "OFLC", "CHVRS", "RATED"];

/// Whether a name is a games age rating board. Film ratings are written the same way, so
/// only these names mean a game's rating.
pub fn is_rating_board(name: &str) -> bool {
    matches!(
        name.trim().to_uppercase().as_str(),
        "ESRB"
            | "PEGI"
            | "CERO"
            | "USK"
            | "ACB"
            | "GRAC"
            | "CLASSIND"
            | "CLASS_IND"
            | "CLASSIFICATIONIND"
            | "ELSPA"
            | "OFLC"
    )
}

/// What a board's rating means, in years. `None`: unknown, or not decided yet (rating
/// pending), which counts as having no rating at all.
pub fn board_age(board: &str, value: &str) -> Option<u8> {
    let mut sys = board.trim().to_uppercase();
    let v = value.trim().replace(' ', "").to_uppercase();
    match sys.as_str() {
        "CLASS_IND" | "CLASSIFICATIONIND" => sys = "CLASSIND".to_string(),
        "OFLC" => sys = "ACB".to_string(),
        _ => {}
    }
    if let Some(found) = board_table(&sys, &v) {
        return found.and_then(age);
    }
    if sys == "PEGI" || sys == "USK" {
        let v = v.strip_prefix("PEGI").unwrap_or(&v);
        let v = v.strip_prefix("USK").unwrap_or(v);
        let v = v.strip_suffix('+').unwrap_or(v);
        if let Ok(n) = v.parse::<i64>()
            && (0..=i64::from(MAX_PLAIN_AGE)).contains(&n)
        {
            return Some(n as u8);
        }
    }
    None
}

/// Whether these words say that something has no rating: nothing at all, or a certificate that means just that. Any other
/// one [`age_for`] has no age for is a rating nobody here knows.
pub fn is_unrated(rating: &str) -> bool {
    let word = rating.rsplit([':', '/']).next().unwrap_or_default();
    let key: String = word.chars().filter(|c| !matches!(c, ' ' | '-' | '_' | '.')).collect();
    matches!(key.to_uppercase().as_str(), "" | "NR" | "UNRATED" | "NOTRATED")
}

/// The youngest age kept for a title with this rating: none for one that has none, and [`crate::UNKNOWN_AGE`] for one
/// nobody here knows, which every age limit keeps out.
pub fn kept_age(rating: &str, country: Option<&str>) -> Option<i64> {
    match age_for(rating, country) {
        Some(age) => Some(i64::from(age)),
        None => (!is_unrated(rating)).then_some(crate::UNKNOWN_AGE),
    }
}

/// The minimum age for a content rating, or `None` if unknown (unrated). Country prefixes
/// ("US:PG-13", "de/12") are accepted. `country` is the country whose certificates the
/// server keeps (a code such as "NZ"); `None`, or a code that is not offered, means the US.
pub fn age_for(rating: &str, country: Option<&str>) -> Option<u8> {
    let upper = rating.trim().to_uppercase();
    let (prefix, r) = country_prefix(&upper);
    // A game's rating names its board, as boards reuse each other's letters.
    let spaced = r.replace(':', " ");
    if let Some((sys, val)) = spaced.split_once(' ')
        && is_rating_board(sys)
    {
        return board_age(sys, val);
    }
    let mut r = r;
    if let Some(i) = r.rfind([':', '/']) {
        r = &r[i + 1..];
    }
    let mut r: String = r.chars().filter(|c| !matches!(c, ' ' | '-' | '_' | '.')).collect();
    // "BBFC 15", "Kijkwijzer 12": a board's name in front of its rating.
    for board in FILM_BOARDS {
        if r.starts_with(board) && r.len() > board.len() {
            r = r[board.len()..].to_string();
            break;
        }
    }
    if r.is_empty() {
        return None;
    }
    // The country's own table first: the one written in front, or the one the server keeps.
    let country = if prefix.is_empty() { rating_country(country) } else { prefix };
    let found = country_age(country, &r)
        .or_else(|| rating_age(&r))
        // "Rated 12+", "16+": a plain number is an age.
        .or_else(|| {
            let n = r.strip_suffix('+').unwrap_or(&r).parse::<i64>().ok()?;
            (0..=i64::from(MAX_PLAIN_AGE)).contains(&n).then_some(n as i8)
        })?;
    age(found)
}

/// One country the settings offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RatingCountryInfo {
    /// Two-letter country code, upper case.
    pub code: &'static str,
    /// The country's name in English.
    pub name: &'static str,
}

const fn country(code: &'static str, name: &'static str) -> RatingCountryInfo {
    RatingCountryInfo { code, name }
}

/// The countries whose certificates can be kept, by name.
pub const RATING_COUNTRIES: &[RatingCountryInfo] = &[
    country("AU", "Australia"),
    country("BR", "Brazil"),
    country("CA", "Canada"),
    country("DK", "Denmark"),
    country("FI", "Finland"),
    country("FR", "France"),
    country("DE", "Germany"),
    country("IN", "India"),
    country("IE", "Ireland"),
    country("IT", "Italy"),
    country("JP", "Japan"),
    country("MX", "Mexico"),
    country("NL", "Netherlands"),
    country("NZ", "New Zealand"),
    country("NO", "Norway"),
    country("PT", "Portugal"),
    country("KR", "South Korea"),
    country("ES", "Spain"),
    country("SE", "Sweden"),
    country("GB", "United Kingdom"),
    country("US", "United States"),
];

/// Whether a code is one of the countries in [`RATING_COUNTRIES`].
pub fn valid_rating_country(code: &str) -> bool {
    RATING_COUNTRIES.iter().any(|c| c.code == code)
}

/// The three-letter lower case name some sources give a country by, for a two-letter code.
pub fn iso3(code: &str) -> Option<&'static str> {
    Some(match code {
        "AU" => "aus",
        "BR" => "bra",
        "CA" => "can",
        "DK" => "dnk",
        "FI" => "fin",
        "FR" => "fra",
        "DE" => "deu",
        "IN" => "ind",
        "IE" => "irl",
        "IT" => "ita",
        "JP" => "jpn",
        "MX" => "mex",
        "NL" => "nld",
        "NZ" => "nzl",
        "NO" => "nor",
        "PT" => "prt",
        "KR" => "kor",
        "ES" => "esp",
        "SE" => "swe",
        "GB" => "gbr",
        "US" => "usa",
        _ => return None,
    })
}

/// The country whose certificates are kept, from the server's setting: the code in upper
/// case when it is one that is offered, else "US".
pub fn rating_country(setting: Option<&str>) -> &'static str {
    let code = setting.map(|c| c.trim().to_uppercase()).unwrap_or_default();
    RATING_COUNTRIES.iter().find(|c| c.code == code).map_or("US", |c| c.code)
}

/// Chooses a title's certificate from what a source gives by country: the kept country's,
/// or else the US one. `get` answers for one country code, with an empty string for none.
pub fn pick_certificate(country: Option<&str>, get: impl Fn(&str) -> String) -> String {
    let c = rating_country(country);
    let v = get(c);
    if !v.trim().is_empty() {
        return v.trim().to_string();
    }
    if c != "US" {
        return get("US").trim().to_string();
    }
    String::new()
}

/// Splits "NZ:M" or "de/12" (already upper case) into the country and the rest, when the
/// front is one of [`RATING_COUNTRIES`]. The country is empty when there is none.
fn country_prefix(r: &str) -> (&'static str, &str) {
    let b = r.as_bytes();
    if b.len() > 3
        && (b[2] == b':' || b[2] == b'/')
        && let Some(front) = r.get(..2)
        && let Some(c) = RATING_COUNTRIES.iter().find(|c| c.code == front)
    {
        return (c.code, r[3..].trim());
    }
    ("", r)
}

/// One step of a rating system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rating {
    /// How the rating is written.
    pub label: &'static str,
    /// The youngest age it is meant for, in years.
    pub age: u8,
}

/// One board's ratings, youngest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct System {
    /// Short id.
    pub id: &'static str,
    /// The board's name.
    pub name: &'static str,
    /// Two-letter country code, or empty when it is used in many.
    pub country: &'static str,
    /// The kinds of media it rates.
    pub kinds: &'static [&'static str],
    /// Its rating steps.
    pub ratings: &'static [Rating],
}

/// The rating for all ages that a country’s film or television board writes.
pub fn all_ages(country: &str, television: bool) -> &'static str {
    let kind = if television { KIND_TV } else { KIND_FILM };
    let board = SYSTEMS.iter().find(|s| s.country == country && s.kinds.contains(&kind));
    let step = board.and_then(|b| b.ratings.iter().rev().find(|r| r.age == 0));
    // A board without such a step: the general one, which every country reads.
    step.map(|r| r.label).filter(|l| age_for(l, Some(country)) == Some(0)).unwrap_or("G")
}

/// The kind of media for films.
pub const KIND_FILM: &str = "film";
/// The kind of media for television.
pub const KIND_TV: &str = "tv";
/// The kind of media for games.
pub const KIND_GAME: &str = "game";
/// The kind of media for music.
pub const KIND_MUSIC: &str = "music";
/// The kind of media for books.
pub const KIND_BOOK: &str = "book";

/// The kinds of media a limit can be set for apart from the rest, in the order settings
/// shows them.
pub const KINDS: &[&str] = &[KIND_FILM, KIND_TV, KIND_GAME, KIND_MUSIC, KIND_BOOK];

/// Whether a name is one of [`KINDS`].
pub fn valid_kind(k: &str) -> bool {
    KINDS.contains(&k)
}

const fn r(label: &'static str, age: u8) -> Rating {
    Rating { label, age }
}

const FILM: &[&str] = &[KIND_FILM];
const TV: &[&str] = &[KIND_TV];
const GAME: &[&str] = &[KIND_GAME];
const MUSIC: &[&str] = &[KIND_MUSIC];
const FILM_TV: &[&str] = &[KIND_FILM, KIND_TV];

const fn system(
    id: &'static str,
    name: &'static str,
    country: &'static str,
    kinds: &'static [&'static str],
    ratings: &'static [Rating],
) -> System {
    System { id, name, country, kinds, ratings }
}

/// The boards the settings offer.
pub const SYSTEMS: &[System] = &[
    system("mpa", "MPA", "US", FILM, &[r("G", 0), r("PG", 10), r("PG-13", 13), r("R", 17), r("NC-17", 18)]),
    system(
        "tvpg",
        "TV Parental Guidelines",
        "US",
        TV,
        &[r("TV-Y", 0), r("TV-G", 0), r("TV-Y7", 7), r("TV-PG", 10), r("TV-14", 14), r("TV-MA", 17)],
    ),
    system(
        "bbfc",
        "BBFC",
        "GB",
        FILM_TV,
        &[r("U", 0), r("PG", 10), r("12A", 12), r("12", 12), r("15", 15), r("18", 18)],
    ),
    system(
        "fsk",
        "FSK",
        "DE",
        FILM_TV,
        &[r("FSK 0", 0), r("FSK 6", 6), r("FSK 12", 12), r("FSK 16", 16), r("FSK 18", 18)],
    ),
    system(
        "kijkwijzer",
        "Kijkwijzer",
        "NL",
        FILM_TV,
        &[r("AL", 0), r("6", 6), r("9", 9), r("12", 12), r("14", 14), r("16", 16), r("18", 18)],
    ),
    system(
        "esrb",
        "ESRB",
        "US",
        GAME,
        &[r("ESRB E", 0), r("ESRB E10+", 10), r("ESRB T", 13), r("ESRB M", 17), r("ESRB AO", 18)],
    ),
    system(
        "pegi",
        "PEGI",
        "",
        GAME,
        &[r("PEGI 3", 3), r("PEGI 7", 7), r("PEGI 12", 12), r("PEGI 16", 16), r("PEGI 18", 18)],
    ),
    system(
        "usk",
        "USK",
        "DE",
        GAME,
        &[r("USK 0", 0), r("USK 6", 6), r("USK 12", 12), r("USK 16", 16), r("USK 18", 18)],
    ),
    system("advisory", "Parental advisory", "", MUSIC, &[r("Clean", 0), r("Explicit", 17)]),
    // Film and television boards of more countries. Their certificates are read by the
    // country the server keeps them for, as letters mean different ages in different places.
    system(
        "acb",
        "Australian Classification",
        "AU",
        FILM_TV,
        &[r("G", 0), r("PG", 10), r("M", 15), r("MA15+", 15), r("R18+", 18)],
    ),
    system(
        "nzcl",
        "NZ Classification Office",
        "NZ",
        FILM_TV,
        &[r("G", 0), r("PG", 10), r("R13", 13), r("R15", 15), r("M", 16), r("R16", 16), r("R18", 18)],
    ),
    system(
        "chvrs",
        "Canadian Home Video Rating",
        "CA",
        FILM_TV,
        &[r("G", 0), r("PG", 10), r("14A", 14), r("18A", 18), r("R", 18)],
    ),
    system("cnc", "CNC", "FR", FILM_TV, &[r("U", 0), r("10", 10), r("12", 12), r("16", 16), r("18", 18)]),
    system(
        "ifco",
        "IFCO",
        "IE",
        FILM_TV,
        &[r("G", 0), r("PG", 10), r("12A", 12), r("15A", 15), r("16", 16), r("18", 18)],
    ),
    system("icaa", "ICAA", "ES", FILM_TV, &[r("A", 0), r("7", 7), r("12", 12), r("16", 16), r("18", 18)]),
    system("mic", "Italian ratings", "IT", FILM_TV, &[r("T", 0), r("6+", 6), r("VM14", 14), r("VM18", 18)]),
    system(
        "classind",
        "ClassInd",
        "BR",
        FILM_TV,
        &[r("L", 0), r("10", 10), r("12", 12), r("14", 14), r("16", 16), r("18", 18)],
    ),
    system("eirin", "Eirin", "JP", FILM_TV, &[r("G", 0), r("PG12", 12), r("R15+", 15), r("R18+", 18)]),
    system("kmrb", "KMRB", "KR", FILM_TV, &[r("ALL", 0), r("12", 12), r("15", 15), r("18", 18)]),
    system("smr", "Statens medieråd", "SE", FILM_TV, &[r("Btl", 0), r("7", 7), r("11", 11), r("15", 15)]),
    system(
        "medietilsynet",
        "Medietilsynet",
        "NO",
        FILM_TV,
        &[r("A", 0), r("6", 6), r("9", 9), r("12", 12), r("15", 15), r("18", 18)],
    ),
    system("medieraadet", "Medierådet", "DK", FILM_TV, &[r("A", 0), r("7", 7), r("11", 11), r("15", 15)]),
    system("kavi", "KAVI", "FI", FILM_TV, &[r("S", 0), r("K7", 7), r("K12", 12), r("K16", 16), r("K18", 18)]),
    system("cbfc", "CBFC", "IN", FILM_TV, &[r("U", 0), r("UA 7+", 7), r("UA 13+", 13), r("UA 16+", 16), r("A", 18)]),
    system("rtc", "RTC", "MX", FILM_TV, &[r("AA", 0), r("A", 0), r("B", 12), r("B15", 15), r("C", 18)]),
    system(
        "cce",
        "CCE",
        "PT",
        FILM_TV,
        &[r("M/3", 3), r("M/6", 6), r("M/12", 12), r("M/14", 14), r("M/16", 16), r("M/18", 18)],
    ),
    // Games boards of more countries.
    system(
        "cero",
        "CERO",
        "JP",
        GAME,
        &[r("CERO A", 0), r("CERO B", 12), r("CERO C", 15), r("CERO D", 17), r("CERO Z", 18)],
    ),
    system(
        "acb-games",
        "Australian Classification (games)",
        "AU",
        GAME,
        &[r("ACB G", 0), r("ACB PG", 8), r("ACB M", 15), r("ACB MA15+", 15), r("ACB R18+", 18)],
    ),
    system("grac", "GRAC", "KR", GAME, &[r("GRAC ALL", 0), r("GRAC 12", 12), r("GRAC 15", 15), r("GRAC 18", 18)]),
    system(
        "classind-games",
        "ClassInd (games)",
        "BR",
        GAME,
        &[
            r("ClassInd L", 0),
            r("ClassInd 10", 10),
            r("ClassInd 12", 12),
            r("ClassInd 14", 14),
            r("ClassInd 16", 16),
            r("ClassInd 18", 18),
        ],
    ),
];

impl System {
    /// The ratings of this system that a limit lets through. `None` is no limit.
    pub fn allowed(&self, max_age: Option<u8>) -> Vec<&'static str> {
        self.ratings.iter().filter(|r| max_age.is_none_or(|m| r.age <= m)).map(|r| r.label).collect()
    }
}

/// Whether a title of this age passes a limit. `max_age` `None` is no limit; `age` `None`
/// is a title with no rating we know, which `unrated` decides.
pub fn allows(max_age: Option<u8>, unrated: bool, age: Option<u8>) -> bool {
    match (max_age, age) {
        (None, _) => true,
        (Some(_), None) => unrated,
        (Some(m), Some(a)) => a <= m,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn af(rating: &str) -> Option<u8> {
        age_for(rating, None)
    }

    #[test]
    fn a_rating_nobody_knows_is_not_the_same_as_none() {
        for (rating, age) in [("PG-13", Some(13)), ("", None), ("Not Rated", None), ("US:NR", None)] {
            assert_eq!(kept_age(rating, None), age, "{rating}");
        }
        assert_eq!(kept_age("Purple", None), Some(crate::UNKNOWN_AGE));
    }

    #[test]
    fn rating_boards() {
        let cases: &[(&str, &str, i32)] = &[
            ("ESRB", "E", 0),
            ("ESRB", "E10+", 10),
            ("ESRB", "T", 13),
            ("ESRB", "M", 17),
            ("ESRB", "AO", 18),
            ("ESRB", "RP", -1),
            ("ESRB", "NOT RATED", -1),
            ("PEGI", "3", 3),
            ("PEGI", "PEGI 18", 18),
            ("PEGI", "12+", 12),
            ("CERO", "A", 0),
            ("CERO", "B", 12),
            ("CERO", "Z", 18),
            ("USK", "6", 6),
            ("USK", "USK 16", 16),
            ("ACB", "MA15+", 15),
            ("ACB", "R18+", 18),
            ("CLASS_IND", "L", 0),
            ("Class_Ind", "14", 14),
            ("GRAC", "ALL", 0),
            ("GRAC", "Testing", -1),
            ("nonsense", "12", -1),
        ];
        for (sys, val, want) in cases {
            let got = board_age(sys, val);
            assert_eq!(got.map_or(-1, i32::from), *want, "board_age({sys}, {val})");
        }
        assert!(!is_rating_board("PG"));
        assert!(is_rating_board("esrb"));
    }

    // A game's rating names its board, so an ESRB M is 17 where an Australian M is 15.
    #[test]
    fn age_for_reads_boards() {
        for (rating, want) in [("ESRB M", 17), ("ESRB:T", 13), ("PEGI 16", 16), ("CERO Z", 18), ("M", 15)] {
            assert_eq!(af(rating), Some(want), "{rating}");
        }
        assert_eq!(af("ESRB RP"), None, "a pending rating is no rating");
    }

    // The same letters mean different ages in different countries.
    #[test]
    fn certificates_are_read_by_their_country() {
        let cases: &[(&str, &str, i32)] = &[
            ("US", "M", 15),
            ("AU", "M", 15),
            ("NZ", "M", 16),
            ("IN", "A", 18),
            ("ES", "A", 0),
            ("CA", "R", 18),
            ("US", "R", 17),
            ("US", "A", -1),
            ("FI", "K12", 12),
            ("MX", "B15", 15),
            ("US", "NZ:M", 16),
            ("NZ", "AU:M", 15),
            ("ES", "in/A", 18),
            ("JP", "CERO Z", 18),
            ("NZ", "US:ESRB M", 17),
            ("PT", "M/12", 12),
        ];
        for (country, rating, want) in cases {
            let got = age_for(rating, Some(country));
            assert_eq!(got.map_or(-1, i32::from), *want, "in {country}, {rating:?}");
        }
        // Not a country we know: the US.
        assert_eq!(rating_country(Some("XX")), "US");
        assert_eq!(rating_country(None), "US");
        assert_eq!(rating_country(Some(" nz ")), "NZ");
        assert_eq!(age_for("M", Some("XX")), Some(15));
        assert_eq!(age_for("A", Some("XX")), None);
    }

    #[test]
    fn pick_certificate_takes_the_chosen_country_then_the_us() {
        let get = |iso: &str| match iso {
            "US" => "PG-13".to_string(),
            "GB" => "12A".to_string(),
            _ => String::new(),
        };
        for (country, want) in [("US", "PG-13"), ("GB", "12A"), ("DE", "PG-13"), ("FR", "PG-13")] {
            assert_eq!(pick_certificate(Some(country), get), want, "in {country}");
        }
        assert_eq!(pick_certificate(Some("GB"), |_| String::new()), "");
        assert_eq!(pick_certificate(Some("US"), |_| String::new()), "");
    }

    // Allowing a title must let every limit see it, in every country offered.
    #[test]
    fn the_rating_for_all_ages_is_one_every_limit_lets_through() {
        for c in RATING_COUNTRIES {
            for television in [false, true] {
                assert_eq!(kept_age(all_ages(c.code, television), Some(c.code)), Some(0), "{}", c.code);
            }
        }
    }

    // A song's parental advisory, once read from its tags, is an age.
    #[test]
    fn songs_advisory_is_read() {
        assert_eq!(af("Explicit"), Some(17));
        assert_eq!(af("Clean"), Some(0));
    }

    #[test]
    fn age_for_common_ratings() {
        let cases = [
            ("G", 0),
            ("PG-13", 13),
            ("pg13", 13),
            ("US:R", 17),
            ("TV-Y7", 7),
            ("TV-MA", 17),
            ("12A", 12),
            ("FSK 16", 16),
            ("de/12", 12),
            ("16+", 16),
        ];
        for (rating, want) in cases {
            assert_eq!(af(rating), Some(want), "{rating}");
        }
        for rating in ["", "NR", "Unrated", "weird"] {
            assert_eq!(af(rating), None, "{rating:?} should be unknown");
        }
    }

    // Every rating a system in settings offers means the age settings says it does.
    #[test]
    fn rating_systems_match_the_ages_titles_get() {
        for sys in SYSTEMS {
            for r in sys.ratings {
                // A board's ratings are read as its country's.
                let label =
                    if sys.country.is_empty() { r.label.to_string() } else { format!("{}:{}", sys.country, r.label) };
                assert_eq!(
                    af(&label),
                    Some(r.age),
                    "{} {:?}: a title rated this gets another age than settings says",
                    sys.name,
                    r.label
                );
            }
        }
        // Other countries' certificates come to an age too.
        let cases = [
            ("NL:9", 9),
            ("Kijkwijzer 14", 14),
            ("de/FSK 6", 6),
            ("GB:12A", 12),
            ("AL", 0),
            ("PEGI 18", 18),
            ("ESRB T", 13),
            ("USK 12", 12),
            ("Explicit", 17),
        ];
        for (rating, want) in cases {
            assert_eq!(af(rating), Some(want), "{rating}");
        }
    }

    // A module's description with an ESRB T rating is for 13 and up.
    #[test]
    fn a_games_rating_from_a_module_is_read() {
        assert_eq!(af("ESRB T"), Some(13));
    }

    #[test]
    fn system_allowed_and_allows() {
        let mpa = &SYSTEMS[0];
        assert_eq!(mpa.allowed(Some(13)), ["G", "PG", "PG-13"]);
        assert_eq!(mpa.allowed(None).len(), 5);
        assert!(allows(None, false, None));
        assert!(!allows(Some(7), false, None));
        assert!(allows(Some(7), true, None));
        assert!(allows(Some(7), false, Some(7)));
        assert!(!allows(Some(7), true, Some(8)));
        assert!(valid_kind("game") && !valid_kind("comic"));
        assert!(valid_rating_country("NZ") && !valid_rating_country("XX"));
        assert_eq!(iso3("NZ"), Some("nzl"));
        // The country tables and the offered countries are the same set.
        assert!(RATING_COUNTRIES.iter().all(|c| iso3(c.code).is_some()));
    }
}
