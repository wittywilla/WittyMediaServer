// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Saying how alike two names are and how sure a match is (LIB-036 to LIB-041), reading exact
//! ids and addresses, and the links to a title's page.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex_lite::Regex;

use crate::model::{Kind, LibType, Source};
use crate::text::title_case;

/// A match is taken without asking only when its score is this or more (LIB-036).
pub const AUTO_MATCH_SCORE: u8 = 85;

/// A match scoring under this needs a look in the queue.
pub const REVIEW_BELOW: u8 = 70;

fn number_word(w: &str) -> Option<&'static str> {
    Some(match w {
        "ii" | "two" | "second" => "2",
        "iii" | "three" | "third" => "3",
        "iv" | "four" | "fourth" => "4",
        "v" | "five" | "fifth" => "5",
        "vi" => "6",
        "vii" => "7",
        "viii" => "8",
        "ix" => "9",
        "x" => "10",
        "part" | "chapter" | "vol" | "volume" => "",
        _ => return None,
    })
}

/// Breaks a title into comparable words: "SHREK_THE_THIRD" and "Shrek the Third" are the same,
/// the, a, an, and, of are dropped, and the numbers in sequels are noticed.
pub fn title_words(s: &str) -> Vec<String> {
    let mut b = String::with_capacity(s.len());
    for r in s.to_lowercase().chars() {
        if r.is_alphabetic() || r.is_numeric() {
            b.push(r);
        } else if r == '\'' || r == '\u{2019}' {
        } else {
            b.push(' ');
        }
    }
    let mut out = Vec::new();
    for w in b.split_whitespace() {
        if matches!(w, "the" | "a" | "an" | "and" | "of") {
            continue;
        }
        if let Some(n) = number_word(w) {
            if !n.is_empty() {
                out.push(n.to_string());
            }
            continue;
        }
        out.push(w.to_string());
    }
    out
}

/// Edit distance between two texts, counted in characters.
pub fn levenshtein(a: &[char], b: &[char]) -> usize {
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let c = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + c);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// "Tale 2" isn't "Tale 3" however alike the rest is.
fn numbers_differ(a: &[String], b: &[String]) -> bool {
    let nums = |w: &[String]| -> Vec<String> {
        w.iter().filter(|x| x.len() < 4 && x.parse::<u32>().is_ok()).cloned().collect()
    };
    nums(a) != nums(b)
}

/// How alike two titles are, from 0 to 1. Stop words are ignored, roman and spelled numbers equal
/// digits, differing sequel numbers cap the score, close spellings count by edit distance, one
/// name inside the other counts, and a single word counts for less.
pub fn title_alike(a: &str, b: &str) -> f64 {
    let (wa, wb) = (title_words(a), title_words(b));
    if wa.is_empty() || wb.is_empty() {
        return 0.0;
    }
    let (ja, jb) = (wa.join(" "), wb.join(" "));
    if ja == jb {
        return 1.0;
    }
    let (ra, rb): (Vec<char>, Vec<char>) = (ja.chars().collect(), jb.chars().collect());
    let ratio = 1.0 - levenshtein(&ra, &rb) as f64 / ra.len().max(rb.len()) as f64;
    let set: HashSet<&String> = wb.iter().collect();
    let shared = wa.iter().filter(|w| set.contains(w)).count();
    let contain = shared as f64 / wa.len().min(wb.len()) as f64;
    let overlap = if wa.len() == 1 || wb.len() == 1 { contain * 0.6 } else { contain * 0.85 };
    let mut s = ratio.max(overlap);
    if numbers_differ(&wa, &wb) && s > 0.55 {
        s = 0.55;
    }
    s
}

/// Rates a result against what is known about a title, with reasons in words a person can check.
/// Returns the score (0 to 100) and the reasons (LIB-037).
pub fn score_match(
    want_title: &str,
    want_year: Option<i32>,
    lib: LibType,
    title: &str,
    year: Option<i32>,
    kind: Kind,
) -> (u8, Vec<String>) {
    let alike = title_alike(want_title, title);
    let mut score = alike * 70.0;
    let mut why = Vec::new();
    why.push(
        if alike >= 0.995 {
            "The name is exactly the same"
        } else if alike >= 0.8 {
            "The name is very close"
        } else if alike >= 0.5 {
            "The name is only partly the same"
        } else {
            "The name is quite different"
        }
        .to_string(),
    );
    match (want_year, year) {
        (None, None) => score += 12.0,
        (None, Some(y)) => {
            score += 15.0;
            why.push(format!("It came out in {y}. The file gives no year to check against"));
        }
        (Some(_), None) => {
            score += 10.0;
            why.push("This result gives no year to check against".to_string());
        }
        (Some(w), Some(y)) if w == y => {
            score += 30.0;
            why.push(format!("Same year ({y})"));
        }
        (Some(w), Some(y)) if (w - y).abs() == 1 => {
            score += 20.0;
            why.push(format!("One year off: the file says {w}, this says {y}"));
        }
        (Some(w), Some(y)) => why.push(format!("Different year: the file says {w}, this says {y}")),
    }
    if (lib.is_film() && kind == Kind::Show) || (lib.is_tv() && kind == Kind::Movie) {
        score -= 15.0;
        let (what, lib_name) = if kind == Kind::Show { ("a show", "movie") } else { ("a movie", "TV") };
        why.push(format!("It's {what}, and this is a {lib_name} library"));
    }
    ((score + 0.5).floor().clamp(0.0, 100.0) as u8, why)
}

/// What to look for when no person typed it: the name, then, if that finds nothing, the name
/// without its first one or two words (LIB-039), as in "Dr Story The Treeline" for "The Treeline".
pub fn search_tries(name: &str) -> Vec<String> {
    let words: Vec<&str> = name.split_whitespace().collect();
    let mut out = vec![name.to_string()];
    let mut n = 1;
    while n <= 2 && words.len() >= n + 2 {
        out.push(words[n..].join(" "));
        n += 1;
    }
    out
}

/// An id a service gives a title: letters, digits and `_ . : -`, up to 80.
pub fn valid_provider_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-'))
}

/// Whether text is an IMDb id (`tt` and 5 to 10 digits).
pub fn is_imdb_id(s: &str) -> bool {
    s.strip_prefix("tt").is_some_and(|d| (5..=10).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether text is a Wikidata id (`Q` and 1 to 12 digits).
pub fn is_wikidata_id(s: &str) -> bool {
    s.strip_prefix('Q').is_some_and(|d| (1..=12).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_digit()))
}

/// A title's page on a service. Only known addresses are built, from an id that has been
/// checked, so a link can't be pointed anywhere else (LIB-041).
pub fn source_url(src: &Source, id: &str) -> String {
    if !valid_provider_id(id) {
        return String::new();
    }
    match src {
        Source::Tmdb => format!("https://www.themoviedb.org/movie/{id}"),
        Source::TmdbTv => format!("https://www.themoviedb.org/tv/{id}"),
        Source::Tvdb => format!("https://thetvdb.com/?tab=series&id={id}"),
        Source::Tvmaze => format!("https://www.tvmaze.com/shows/{id}"),
        Source::Anilist => format!("https://anilist.co/anime/{id}"),
        Source::Wikidata => format!("https://www.wikidata.org/wiki/{id}"),
        _ => String::new(),
    }
}

/// An exact reference someone typed: an id or an address. `source` is `imdb` for an IMDb id
/// (which is not a service of ours: it is looked up through the others).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchRef {
    /// `tmdb`, `tmdb-tv`, `tvdb`, `tvmaze`, `anilist`, `wikidata` or `imdb`.
    pub source: String,
    /// The id.
    pub id: String,
}

fn mref(source: &str, id: &str) -> MatchRef {
    MatchRef { source: source.to_string(), id: id.to_string() }
}

static REF_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(tmdb|tmdb-tv|tmdbtv|tv|tvdb|thetvdb|tvmaze|anilist|imdb|wikidata)[ :=-]+\s*(\S+)$")
        .expect("a fixed pattern")
});
static ID_TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[\[{(]\s*(tmdbid|tmdb|imdbid|imdb|tvdbid|tvdb|tvmazeid|tvmaze|anilistid|anilist)[-= :]\s*([a-z0-9]{1,16})\s*[\]})]").expect("a fixed pattern")
});

fn leading_digits(s: &str) -> Option<&str> {
    let n = s.bytes().take_while(u8::is_ascii_digit).count();
    (n > 0).then(|| &s[..n])
}

/// Recognises a TMDB, IMDb, TheTVDB, TVmaze, AniList or Wikidata id or address (LIB-040).
pub fn parse_match_ref(q: &str) -> Option<MatchRef> {
    let q = q.trim();
    if q.is_empty() || q.len() > 500 {
        return None;
    }
    if is_imdb_id(q) {
        return Some(mref("imdb", q));
    }
    if is_wikidata_id(q) {
        return Some(mref("wikidata", q));
    }
    if let Some(m) = REF_PREFIX.captures(q) {
        let src = match m[1].to_lowercase().as_str() {
            "thetvdb" => "tvdb".to_string(),
            "tmdbtv" | "tv" => "tmdb-tv".to_string(),
            s => s.to_string(),
        };
        return valid_provider_id(&m[2]).then(|| mref(&src, &m[2]));
    }
    let l = q.to_lowercase();
    if !l.starts_with("http://") && !l.starts_with("https://") {
        return None;
    }
    let u = url::Url::parse(q).ok()?;
    let host = u.host_str()?.to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let mut parts: Vec<String> = u.path().trim_matches('/').split('/').map(str::to_string).collect();
    match host {
        "themoviedb.org" => {
            // An address can start with a language: /en/movie/123-a-name.
            if parts.len() > 2 && parts[0].len() <= 5 && parts[0] != "movie" && parts[0] != "tv" {
                parts.remove(0);
            }
            let seg = |i: usize| parts.get(i).map(String::as_str).unwrap_or("");
            let id = leading_digits(seg(1))?;
            match seg(0) {
                "movie" => Some(mref("tmdb", id)),
                "tv" => Some(mref("tmdb-tv", id)),
                _ => None,
            }
        }
        "imdb.com" | "m.imdb.com" => parts.iter().find(|p| is_imdb_id(p)).map(|p| mref("imdb", p)),
        "tvmaze.com" => {
            if parts.first().map(String::as_str) == Some("shows") {
                return leading_digits(parts.get(1)?).map(|id| mref("tvmaze", id));
            }
            None
        }
        "thetvdb.com" => {
            if let Some((_, v)) = u.query_pairs().find(|(k, _)| k == "id")
                && let Some(id) = leading_digits(&v)
            {
                return Some(mref("tvdb", id));
            }
            if parts.first().map(String::as_str) == Some("series")
                && let Some(s) = parts.get(1)
                && valid_provider_id(s)
            {
                return Some(mref("tvdb", s));
            }
            None
        }
        "anilist.co" => {
            if parts.first().map(String::as_str) == Some("anime") {
                return leading_digits(parts.get(1)?).map(|id| mref("anilist", id));
            }
            None
        }
        "wikidata.org" => parts.iter().find(|p| is_wikidata_id(p)).map(|p| mref("wikidata", p)),
        _ => None,
    }
}

/// Reads an id out of a file or folder name such as `My Film (2001) [tmdbid-123]` or `{imdb-tt0000001}`.
/// An id in a name always wins over a search.
pub fn id_tag(name: &str) -> Option<MatchRef> {
    let m = ID_TAG.captures(name)?;
    let kind = m[1].to_lowercase();
    let src = kind.strip_suffix("id").unwrap_or(&kind).to_string();
    let id = m[2].to_lowercase();
    if src == "imdb" && !is_imdb_id(&id) {
        return None;
    }
    Some(MatchRef { source: src, id })
}

/// A name with its id tags taken out, so they don't end up in a title.
pub fn strip_id_tags(name: &str) -> String {
    ID_TAG.replace_all(name, "").trim().to_string()
}

static YEAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.*?)[\s._(\[-]+((?:19|20)\d{2})[\s._)\]-]*(.*)$").expect("a fixed pattern"));
static JUNK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[\s._-]*(1080p|2160p|720p|480p|4k|uhd|bluray|blu-ray|bdrip|brrip|dvdrip|dvd|web-?dl|webrip|hdtv|x264|x265|h\.?264|h\.?265|hevc|aac|ac3|dts|remux|proper|repack|extended|unrated|directors?\.?cut|multi|dual|hdr|dv)\b.*$").expect("a fixed pattern")
});
static SPACERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[._]+").expect("a fixed pattern"));
static CATALOG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{3,}([A-Z][a-z])").expect("a fixed pattern"));

/// Guesses a title and a year from a name someone typed or a file name, for a typed search such
/// as "Paper Lantern 2011". (The file-name rules proper belong to the names crate; this is the
/// part a typed search needs.)
pub fn parse_name(name: &str) -> (String, Option<i32>) {
    let mut n = CATALOG.replace(name, "$1").into_owned();
    for cut in [" ... ", "\u{2026}"] {
        if let Some(i) = n.find(cut)
            && i > 0
        {
            n.truncate(i);
        }
    }
    let mut year = None;
    if let Some(m) = YEAR.captures(&n)
        && !m[1].trim().is_empty()
    {
        year = m[2].parse().ok();
        n = m[1].to_string();
    }
    let n = JUNK.replace(&n, "").into_owned();
    let n = SPACERS.replace_all(&n, " ");
    let n = n
        .trim_matches(|c| matches!(c, ' ' | '-' | '(' | ')' | '[' | ']'))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let n = if n.is_empty() { name.to_string() } else { n };
    if n == n.to_uppercase() && n.len() > 3 { (title_case(&n.to_lowercase()), year) } else { (n, year) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_alike_follows_the_rules() {
        assert_eq!(title_alike("SHREK_THE_THIRD", "Shrek the Third"), 1.0);
        assert!(title_alike("A Tale 2", "A Tale 3") <= 0.56, "sequels aren't the same film");
        assert_eq!(title_alike("Tale Part II", "Tale 2"), 1.0, "II is 2");
        assert_eq!(title_alike("Tale Second", "Tale 2"), 1.0, "second is 2");
        assert!(title_alike("Dr Story The Treeline", "The Treeline") >= 0.5, "one inside the other");
        assert!(title_alike("Harbour Lights", "Completely Different") <= 0.3);
        assert_eq!(title_alike("The A An And Of", "Of"), 0.0, "only stop words");
        assert!(title_alike("Harbour Lights", "Harbor Lights") > 0.8, "close spellings");
        // A single word counts for less than the same share of a longer name.
        assert!(title_alike("Lantern", "Lantern Keepers") < title_alike("Paper Lantern Keepers", "Lantern Keepers"));
    }

    #[test]
    fn scores_say_why() {
        let (s, why) =
            score_match("Harbour Lights", Some(2004), LibType::Movies, "Harbour Lights", Some(2004), Kind::Movie);
        assert_eq!(s, 100);
        assert_eq!(why, vec!["The name is exactly the same", "Same year (2004)"]);
        let (s, why) =
            score_match("Harbour Lights", Some(2004), LibType::Movies, "Harbour Lights", Some(2005), Kind::Movie);
        assert_eq!(s, 90);
        assert!(why[1].starts_with("One year off"));
        let (s, why) =
            score_match("Harbour Lights", Some(2004), LibType::Movies, "Harbour Lights", Some(1950), Kind::Movie);
        assert_eq!(s, 70);
        assert!(why.join(" ").contains("Different year"));
        let (s, _) = score_match("Harbour Lights", None, LibType::Movies, "Harbour Lights", None, Kind::Movie);
        assert_eq!(s, 82);
        let (s, why) = score_match("Harbour Lights", None, LibType::Movies, "Harbour Lights", Some(2004), Kind::Movie);
        assert_eq!(s, 85);
        assert!(why[1].contains("The file gives no year"));
        let (s, _) = score_match("Harbour Lights", Some(2004), LibType::Movies, "Harbour Lights", None, Kind::Movie);
        assert_eq!(s, 80);
        // A show found for a film loses 15, and the reverse.
        let (s, why) =
            score_match("Harbour Lights", Some(2004), LibType::Movies, "Harbour Lights", Some(2004), Kind::Show);
        assert_eq!(s, 85);
        assert!(why.last().unwrap().contains("a show, and this is a movie library"));
        let (s, why) =
            score_match("Harbour Lights", Some(2004), LibType::Shows, "Harbour Lights", Some(2004), Kind::Movie);
        assert_eq!(s, 85);
        assert!(why.last().unwrap().contains("a movie, and this is a TV library"));
        let (s, _) = score_match("Aaa", Some(1990), LibType::Anime, "Zzz Qqq", Some(2020), Kind::Movie);
        assert_eq!(s, 0, "never below 0");
    }

    #[test]
    fn name_alone_is_at_most_70_and_year_at_most_30() {
        let (s, _) =
            score_match("Harbour Lights", Some(2004), LibType::Movies, "Harbour Lights", Some(1999), Kind::Movie);
        assert_eq!(s, 70);
        let (s, _) =
            score_match("Nothing Alike", Some(2004), LibType::Movies, "Harbour Lights", Some(2004), Kind::Movie);
        assert!(s <= 40);
    }

    #[test]
    fn searches_retry_without_the_first_words() {
        assert_eq!(
            search_tries("Dr Story The Treeline"),
            vec!["Dr Story The Treeline", "Story The Treeline", "The Treeline"]
        );
        assert_eq!(search_tries("Two Words"), vec!["Two Words"]);
        assert_eq!(search_tries("Three Word Name"), vec!["Three Word Name", "Word Name"]);
        assert_eq!(search_tries("One"), vec!["One"]);
    }

    #[test]
    fn match_refs_are_read() {
        for (q, src, id) in [
            ("tt0000123", "imdb", "tt0000123"),
            ("https://www.imdb.com/title/tt0000123/?ref_=x", "imdb", "tt0000123"),
            ("https://www.themoviedb.org/movie/12-a-made-up", "tmdb", "12"),
            ("https://www.themoviedb.org/tv/34-a-show", "tmdb-tv", "34"),
            ("https://www.themoviedb.org/en/movie/56-a-film", "tmdb", "56"),
            ("https://www.themoviedb.org/movie/12/images", "tmdb", "12"),
            ("https://www.tvmaze.com/shows/56/a-show", "tvmaze", "56"),
            ("https://thetvdb.com/?tab=series&id=78", "tvdb", "78"),
            ("https://thetvdb.com/series/a-show", "tvdb", "a-show"),
            ("https://anilist.co/anime/90/x", "anilist", "90"),
            ("https://www.wikidata.org/wiki/Q42", "wikidata", "Q42"),
            ("Q42", "wikidata", "Q42"),
            ("tmdb:12", "tmdb", "12"),
            ("tvdb 78", "tvdb", "78"),
            ("TVmaze: 56", "tvmaze", "56"),
            ("thetvdb=9", "tvdb", "9"),
            ("tmdbtv-5", "tmdb-tv", "5"),
        ] {
            assert_eq!(parse_match_ref(q), Some(mref(src, id)), "{q}");
        }
        for q in [
            "A Film",
            "https://example.com/movie/12",
            "Quarter 12",
            "tt12",
            "http://localhost/admin",
            "tmdb:../../etc",
            "",
            "Q",
        ] {
            assert_eq!(parse_match_ref(q), None, "{q:?} should be a search");
        }
    }

    #[test]
    fn links_are_built_only_for_known_services_and_checked_ids() {
        assert_eq!(source_url(&Source::Tmdb, "../evil"), "");
        assert_eq!(source_url(&Source::Other("somewhere".into()), "1"), "");
        assert_eq!(source_url(&Source::Agent("x".into()), "1"), "");
        assert_eq!(source_url(&Source::Tmdb, ""), "");
        assert_eq!(source_url(&Source::Tmdb, "12"), "https://www.themoviedb.org/movie/12");
        assert_eq!(source_url(&Source::TmdbTv, "12"), "https://www.themoviedb.org/tv/12");
        assert_eq!(source_url(&Source::Tvdb, "7"), "https://thetvdb.com/?tab=series&id=7");
        assert_eq!(source_url(&Source::Tvmaze, "7"), "https://www.tvmaze.com/shows/7");
        assert_eq!(source_url(&Source::Anilist, "7"), "https://anilist.co/anime/7");
        assert_eq!(source_url(&Source::Wikidata, "Q7"), "https://www.wikidata.org/wiki/Q7");
        assert_eq!(source_url(&Source::Wikidata, &"x".repeat(81)), "");
    }

    #[test]
    fn ids_in_names_are_read_and_removed() {
        assert_eq!(id_tag("Harbour Lights (2004) [tmdbid-2]"), Some(mref("tmdb", "2")));
        assert_eq!(id_tag("Harbour Lights {imdb-tt0000123}"), Some(mref("imdb", "tt0000123")));
        assert_eq!(id_tag("Show [tvdb-456]"), Some(mref("tvdb", "456")));
        assert_eq!(id_tag("Show (anilistid=77)"), Some(mref("anilist", "77")));
        assert_eq!(id_tag("Film {imdb-12}"), None);
        assert_eq!(id_tag("Plain Name"), None);
        assert_eq!(strip_id_tags("Harbour Lights [tmdbid-2]"), "Harbour Lights");
    }

    #[test]
    fn typed_names_give_a_year() {
        assert_eq!(parse_name("Paper Lantern 2011"), ("Paper Lantern".into(), Some(2011)));
        assert_eq!(parse_name("Paper.Lantern.2011.1080p.BluRay.x264"), ("Paper Lantern".into(), Some(2011)));
        assert_eq!(parse_name("THE PAPER LANTERN"), ("The Paper Lantern".into(), None));
        assert_eq!(parse_name("Harbour Lights"), ("Harbour Lights".into(), None));
    }
}
