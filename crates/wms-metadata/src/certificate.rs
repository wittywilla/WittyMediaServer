// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Choosing a title's certificate (PG-13, 12A...) from what a service gives country by country.

/// The three-letter names TheTVDB gives countries by, for the countries whose certificates are
/// known.
pub const ISO3: &[(&str, &str)] = &[
    ("AU", "aus"),
    ("BR", "bra"),
    ("CA", "can"),
    ("DK", "dnk"),
    ("FI", "fin"),
    ("FR", "fra"),
    ("DE", "deu"),
    ("IN", "ind"),
    ("IE", "irl"),
    ("IT", "ita"),
    ("JP", "jpn"),
    ("MX", "mex"),
    ("NL", "nld"),
    ("NZ", "nzl"),
    ("NO", "nor"),
    ("PT", "prt"),
    ("KR", "kor"),
    ("ES", "esp"),
    ("SE", "swe"),
    ("GB", "gbr"),
    ("US", "usa"),
];

/// The three-letter name of a two-letter country.
pub fn iso3(two: &str) -> Option<&'static str> {
    ISO3.iter().find(|(t, _)| *t == two).map(|(_, three)| *three)
}

/// The two-letter country of a three-letter name (any case).
pub fn iso2(three: &str) -> Option<&'static str> {
    ISO3.iter().find(|(_, t)| t.eq_ignore_ascii_case(three)).map(|(two, _)| *two)
}

/// A title's certificate: the chosen country's, or else the US one. `get` answers for one country
/// (two letters) with "" for none.
pub fn pick_certificate(country: &str, get: impl Fn(&str) -> String) -> String {
    let c = if country.len() == 2 { country.to_ascii_uppercase() } else { "US".to_string() };
    let v = get(&c);
    if !v.trim().is_empty() {
        return v.trim().to_string();
    }
    if c != "US" { get("US").trim().to_string() } else { String::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chosen_country_then_the_us() {
        let get = |iso: &str| match iso {
            "GB" => "12A".to_string(),
            "US" => " PG-13 ".to_string(),
            _ => String::new(),
        };
        assert_eq!(pick_certificate("GB", get), "12A");
        assert_eq!(pick_certificate("DE", get), "PG-13");
        assert_eq!(pick_certificate("US", get), "PG-13");
        assert_eq!(pick_certificate("zz", |_| String::new()), "");
        assert_eq!(iso3("GB"), Some("gbr"));
        assert_eq!(iso2("GBR"), Some("GB"));
    }
}
