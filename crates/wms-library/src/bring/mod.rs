// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Bringing people's things over from another media server: what they watched, where they were, what they liked, and
//! their lists.
//!
//! The file is one a person picked, and is not trusted: `database.rs` reads databases and `table.rs` reads lists, both
//! into the plain [`Brought`] here, within the limits below. More than a limit is refused, never cut short in silence.
//! Only the columns named in the readers are read. None of them holds a password, a token or a key, and the database
//! itself refuses to read any other. Nothing here writes to the file, follows a path in it or opens another.
//!
//! `keep.rs` looks for the titles here, takes everything in, and takes it back again.

mod database;
mod go;
mod go_take;
mod keep;
mod table;

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::Path;

pub use go::{OldLibrary, OldPerson, OldServer, old_database, old_port, pack_old, read_old};
pub use go_take::{GoPlan, GoReport};
pub use keep::{BroughtCounts, BroughtMatches, BroughtRun, TakeIn, Undone};

use crate::history_file::Kept;

/// The largest list (CSV, JSON or gathered NFO files) that is read. These are read whole.
pub const MOST_LIST_BYTES: u64 = 32 << 20;
/// The most titles, and the most marks people made on them, in one file.
const MOST_KEPT: usize = 400_000;
/// The most text kept of one file, in bytes.
const MOST_TEXT: usize = 64 << 20;
/// The most people in one file.
const MOST_PEOPLE: usize = 500;
/// The most lists, and the most titles in all of them.
const MOST_LISTS: usize = 2_000;
/// The longest a name is kept, in characters.
const LONGEST: usize = 300;
/// The most dates kept for one title and person.
const MOST_DATES: usize = 500;

/// Why a file can't be used, in words to show. None of them repeats what is in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Unread {
    /// Not a file of a kind that is known here.
    #[error(
        "This isn’t a file the server knows. Check the steps for where you’re coming from, and choose the file they name."
    )]
    Unknown,
    /// It looks right and can't be read.
    #[error(
        "The file is damaged or was copied while the other server was running. Stop the other server, copy the file again and choose the copy."
    )]
    Broken,
    /// Past a limit.
    #[error("There is more in this file than the server takes at once. If it is a list, split it into smaller ones.")]
    TooMuch,
    /// Reading it took too long.
    #[error("Reading this file took too long, so it was stopped. Nothing was changed.")]
    TooSlow,
    /// Only the file with the names was chosen.
    #[error("This file only holds the names of the people. Choose library.db as well, from the same folder.")]
    OnlyNames,
    /// Files that don't belong together.
    #[error("These files don’t belong together. Choose the files of one server only.")]
    Mixed,
    /// Nothing anybody watched, rated or listed.
    #[error("Nothing was found in this file that can be brought over: no watched titles, places, ratings or lists.")]
    Nothing,
}

/// The kinds of file, by how they are built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BringSource {
    /// A server's database with sections, whose marks go by each title's own address.
    Sections,
    /// A server's database of items, with the people beside them.
    Items,
    /// A player's own database, for one person.
    Player,
    /// A list: CSV or JSON.
    List,
    /// The NFO files beside the media.
    Sidecars,
}

impl BringSource {
    /// Its word in the database and the contract.
    pub fn word(self) -> &'static str {
        match self {
            BringSource::Sections => "sections",
            BringSource::Items => "items",
            BringSource::Player => "player",
            BringSource::List => "list",
            BringSource::Sidecars => "sidecars",
        }
    }
}

/// A title as the other server told it.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Thing {
    pub told: Kept,
    /// The end of its file's path, for comparing: the folder and the file's name without its ending, in lower case.
    pub file: Option<String>,
}

/// What one person did with one title.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Mark {
    pub watched: bool,
    pub plays: i64,
    pub position_ms: i64,
    /// When it was last played, in seconds since 1970.
    pub at: Option<i64>,
    /// From 0 to 10.
    pub rating: Option<f64>,
    pub liked: bool,
    pub disliked: bool,
    pub later: bool,
    /// Each time it was watched to the end, as far as that is known.
    pub times: Vec<i64>,
}

impl Mark {
    /// This server knows like and dislike, and no stars: 7 and more of 10 is a like, 4 and less a dislike.
    pub fn reaction(&self) -> i64 {
        match self.rating {
            _ if self.liked => 1,
            _ if self.disliked => -1,
            Some(r) if r >= 7.0 => 1,
            Some(r) if r > 0.0 && r <= 4.0 => -1,
            _ => 0,
        }
    }

    /// Rated, and neither high nor low enough to be a like or a dislike.
    fn between(&self) -> bool {
        self.reaction() == 0 && self.rating.is_some_and(|r| r > 0.0)
    }

    fn says_something(&self) -> bool {
        self.watched || self.plays > 0 || self.position_ms > 0 || self.later || self.reaction() != 0 || self.between()
    }

    fn started(&self) -> bool {
        !self.watched && self.position_ms > 0
    }
}

/// A list or a collection.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Listed {
    /// Whose it is. `None`: everybody's.
    pub person: Option<usize>,
    pub name: String,
    pub things: Vec<usize>,
}

/// What a file holds, once read. The file itself isn't needed any more.
#[derive(Debug, Clone, PartialEq)]
pub struct Brought {
    /// What kind of file it was.
    pub source: BringSource,
    /// The people's names. Empty for one the file doesn't name.
    pub people: Vec<String>,
    /// Whether the names of the people are missing because a second file wasn't chosen.
    pub names_missing: bool,
    pub(crate) things: Vec<Thing>,
    pub(crate) marks: Vec<(usize, usize, Mark)>,
    pub(crate) lists: Vec<Listed>,
}

/// How much one person has in the file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BroughtPerson {
    /// Their name there. Empty when the file doesn't say.
    pub name: String,
    /// Titles watched to the end.
    pub watched: usize,
    /// Titles they are part way through.
    pub started: usize,
    /// Titles they rated high or low, liked or marked as a favourite.
    pub rated: usize,
    /// Titles they rated in the middle, which stay behind.
    pub between: usize,
    /// Their lists.
    pub lists: usize,
}

impl Brought {
    /// How much each person has.
    pub fn each(&self) -> Vec<BroughtPerson> {
        let named = |n: &String| BroughtPerson { name: n.clone(), ..BroughtPerson::default() };
        let mut all: Vec<BroughtPerson> = self.people.iter().map(named).collect();
        let mut later = vec![false; all.len()];
        for (person, _, m) in &self.marks {
            let p = &mut all[*person];
            p.watched += usize::from(m.watched);
            p.started += usize::from(m.started());
            p.rated += usize::from(m.reaction() != 0);
            p.between += usize::from(m.between());
            later[*person] |= m.later;
        }
        for person in self.lists.iter().filter_map(|l| l.person) {
            all[person].lists += 1;
        }
        for (p, later) in all.iter_mut().zip(later) {
            p.lists += usize::from(later);
        }
        all
    }

    /// How many lists are everybody's.
    pub fn shared_lists(&self) -> usize {
        self.lists.iter().filter(|l| l.person.is_none()).count()
    }
}

/// Reads the files of one server. The files are only read, and may go afterwards. It works for a while: not for a thread
/// that answers requests.
pub fn read_brought(files: &[&Path]) -> Result<Brought, Unread> {
    let mut databases = Vec::new();
    let mut lists = Vec::new();
    for file in files {
        let mut head = [0u8; 16];
        let read = std::fs::File::open(file).and_then(|mut f| f.read(&mut head)).map_err(|_| Unread::Broken)?;
        if read == 16 && &head == b"SQLite format 3\0" { databases.push(*file) } else { lists.push(*file) }
    }
    let brought = match (databases.as_slice(), lists.as_slice()) {
        ([], [one]) => table::read(one)?,
        ([], []) => return Err(Unread::Unknown),
        (all, []) => database::read(all)?,
        ([], _) => return Err(Unread::Mixed),
        _ => return Err(Unread::Mixed),
    };
    if brought.marks.is_empty() && brought.lists.is_empty() { Err(Unread::Nothing) } else { Ok(brought) }
}

/// Puts a [`Brought`] together, within the limits.
#[derive(Debug, Default)]
struct Builder {
    people: Vec<String>,
    person_at: HashMap<String, usize>,
    things: Vec<Thing>,
    marks: BTreeMap<(usize, usize), Mark>,
    lists: Vec<Listed>,
    text: usize,
}

impl Builder {
    fn person(&mut self, key: &str, name: &str) -> Result<usize, Unread> {
        if let Some(at) = self.person_at.get(key) {
            return Ok(*at);
        }
        if self.people.len() >= MOST_PEOPLE {
            return Err(Unread::TooMuch);
        }
        self.people.push(clipped(name));
        self.person_at.insert(key.to_owned(), self.people.len() - 1);
        Ok(self.people.len() - 1)
    }

    fn thing(&mut self, mut thing: Thing) -> Result<usize, Unread> {
        let k = &mut thing.told;
        k.title = clipped(&k.title);
        for text in [&mut k.show, &mut k.artist, &mut k.album] {
            *text = text.take().map(|t| clipped(&t)).filter(|t| !t.is_empty());
        }
        let ids = k.ids.iter().chain(&k.show_ids).map(|(a, b)| a.len() + b.len()).sum::<usize>();
        let names = [&k.show, &k.artist, &k.album, &thing.file].into_iter().flatten().map(String::len).sum::<usize>();
        self.text += k.title.len() + ids + names;
        if self.things.len() >= MOST_KEPT || self.text > MOST_TEXT {
            return Err(Unread::TooMuch);
        }
        self.things.push(thing);
        Ok(self.things.len() - 1)
    }

    fn mark(&mut self, person: usize, thing: usize) -> Result<&mut Mark, Unread> {
        if self.marks.len() >= MOST_KEPT && !self.marks.contains_key(&(person, thing)) {
            return Err(Unread::TooMuch);
        }
        Ok(self.marks.entry((person, thing)).or_default())
    }

    fn list(&mut self, person: Option<usize>, name: &str, things: Vec<usize>) -> Result<(), Unread> {
        let name = clipped(name).chars().take(200).collect::<String>().trim().to_owned();
        if name.is_empty() || things.is_empty() {
            return Ok(());
        }
        let held: usize = self.lists.iter().map(|l| l.things.len()).sum();
        if self.lists.len() >= MOST_LISTS || held + things.len() > MOST_KEPT {
            return Err(Unread::TooMuch);
        }
        self.lists.push(Listed { person, name, things });
        Ok(())
    }

    /// Without the people who have nothing, and the titles nobody marked or listed.
    fn done(mut self, source: BringSource, now: i64) -> Brought {
        self.marks.retain(|_, m| m.says_something());
        for m in self.marks.values_mut() {
            let real = |t: &i64| *t > 0;
            m.at = m.at.filter(real).map(|t| t.min(now));
            m.times.retain(real);
            m.times.iter_mut().for_each(|t| *t = (*t).min(now));
            m.times.sort_unstable();
            m.times.dedup();
            m.times.truncate(MOST_DATES);
            // A title watched on a day it is known for was last played then at the earliest.
            m.at = m.at.max(m.times.last().copied());
            m.plays = m.plays.clamp(0, 100_000).max(i64::from(m.watched));
            m.position_ms = if m.watched { 0 } else { m.position_ms.max(0) };
        }
        let mut person_to = vec![None; self.people.len()];
        let mut thing_to = vec![None; self.things.len()];
        for (person, thing) in self.marks.keys() {
            person_to[*person] = Some(0);
            thing_to[*thing] = Some(0);
        }
        for list in &self.lists {
            list.person.iter().for_each(|p| person_to[*p] = Some(0));
            list.things.iter().for_each(|t| thing_to[*t] = Some(0));
        }
        for to in [&mut person_to, &mut thing_to] {
            to.iter_mut().flatten().enumerate().for_each(|(n, place)| *place = n);
        }
        let person = |p: usize| person_to[p].unwrap_or_default();
        let thing = |t: usize| thing_to[t].unwrap_or_default();
        let kept = |to: &[Option<usize>], at: usize| to[at].is_some();
        let marks = self.marks.into_iter().map(|((p, t), m)| (person(p), thing(t), m)).collect();
        let lists = self.lists.into_iter().map(|l| Listed {
            person: l.person.map(person),
            name: l.name,
            things: l.things.into_iter().map(thing).collect(),
        });
        Brought {
            source,
            lists: lists.collect(),
            marks,
            people: self.people.into_iter().enumerate().filter(|(i, _)| kept(&person_to, *i)).map(|(_, p)| p).collect(),
            things: self.things.into_iter().enumerate().filter(|(i, _)| kept(&thing_to, *i)).map(|(_, t)| t).collect(),
            names_missing: false,
        }
    }
}

/// A text from the file as one short line without control characters.
fn clipped(text: &str) -> String {
    let line: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(LONGEST).collect();
    line.trim().to_owned()
}

/// The catalogues whose numbers tell a title here, by the names other programs give them.
fn catalogue(name: &str) -> Option<&'static str> {
    let bare: String = name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    Some(match bare.as_str() {
        "tmdb" | "themoviedb" | "tmdbid" => "tmdb",
        "imdb" | "imdbid" => "imdb",
        "tvdb" | "thetvdb" | "tvdbid" => "tvdb",
        "tvmaze" | "tvmazeid" => "tvmaze",
        "anilist" | "anilistid" => "anilist",
        _ => return None,
    })
}

/// A catalogue's number, when it looks like one.
fn number_in(catalogue: &str, id: &str) -> Option<String> {
    let id = id.trim();
    let digits = if catalogue == "imdb" { id.strip_prefix("tt")? } else { id };
    let fine = !digits.is_empty() && digits.len() <= 12 && digits.bytes().all(|b| b.is_ascii_digit());
    fine.then(|| id.to_owned())
}

fn add_id(ids: &mut BTreeMap<String, String>, name: &str, id: &str) {
    if let Some((of, id)) = catalogue(name).and_then(|of| number_in(of, id).map(|id| (of, id))) {
        ids.entry(of.to_owned()).or_insert(id);
    }
}

/// The end of a path, from any system, for comparing: only text, and never opened.
pub(crate) fn end_of(path: &str) -> Option<String> {
    let mut parts = path.rsplit(['/', '\\']).filter(|p| !p.is_empty());
    let file = parts.next()?;
    let folder = parts.next()?;
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    let short = |s: &str| s.chars().take(LONGEST).collect::<String>().to_lowercase();
    (!stem.is_empty()).then(|| format!("{}/{}", short(folder), short(stem)))
}

/// A time as other programs write it: seconds since 1970, or a date with or without a time and a zone. One without a
/// zone is this computer's own time, or UTC when `utc`.
fn time_of(text: &str, utc: bool) -> Option<i64> {
    let text = text.trim().trim_end_matches(" UTC");
    if let Ok(n) = text.parse::<i64>() {
        // A bare year, or 20240105, is no time.
        return if n > 100_000_000_000 { Some(n / 1000) } else { (n > 100_000_000).then_some(n) };
    }
    if let Ok(at) = text.parse::<jiff::Timestamp>() {
        return Some(at.as_second());
    }
    let zone = if utc { jiff::tz::TimeZone::UTC } else { jiff::tz::TimeZone::system() };
    let at = text
        .parse::<jiff::civil::DateTime>()
        .or_else(|_| text.parse::<jiff::civil::Date>().map(|d| d.at(12, 0, 0, 0)))
        .ok()?;
    at.to_zoned_datetime(zone).ok().map(|z| z.timestamp().as_second())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_as_programs_write_them() {
        assert_eq!(time_of("1700000000", false), Some(1_700_000_000));
        assert_eq!(time_of("1700000000000", false), Some(1_700_000_000));
        assert_eq!(time_of("2023-11-14 22:13:20.0000000Z", false), Some(1_700_000_000));
        assert_eq!(time_of("2023-11-14T22:13:20Z", false), Some(1_700_000_000));
        assert_eq!(time_of("2023-11-14 22:13:20", true), Some(1_700_000_000));
        assert!(time_of("2023-11-14", false).is_some());
        assert_eq!(time_of("2023", false), None);
        assert_eq!(time_of("yesterday", false), None);
    }

    #[test]
    fn paths_are_only_compared_by_their_ends() {
        assert_eq!(
            end_of("/media/Films/Paper Boats (2020)/Paper Boats.mkv").unwrap(),
            "paper boats (2020)/paper boats"
        );
        assert_eq!(end_of(r"D:\Films\Paper Boats (2020)\Paper Boats.mp4").unwrap(), "paper boats (2020)/paper boats");
        assert_eq!(end_of("file.mkv"), None);
    }

    #[test]
    fn stars_become_likes_only_at_the_ends() {
        let of = |r| Mark { rating: Some(r), ..Mark::default() }.reaction();
        assert_eq!([of(0.0), of(1.0), of(4.0), of(5.0), of(6.9), of(7.0), of(10.0)], [0, -1, -1, 0, 0, 1, 1]);
    }

    #[test]
    fn only_numbers_that_look_like_one_are_kept() {
        let mut ids = BTreeMap::new();
        add_id(&mut ids, "Tmdb", "603");
        add_id(&mut ids, "imdb", "603");
        add_id(&mut ids, "TheTVDB", "../../etc");
        assert_eq!(ids.into_iter().collect::<Vec<_>>(), [("tmdb".to_owned(), "603".to_owned())]);
    }
}
