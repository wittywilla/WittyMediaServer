// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Takes in what [`super::go`] read, in the last transaction of the import: the people with their limits, the details
//! of the titles that are found again, what each person watched and liked, and their lists.
//!
//! A title is found by its file's place in its library's folder; else by its catalogue numbers, or its title and year.
//! What isn't found is left to the scan.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use wms_core::{AgeLimit, Channels, Feature, KindAges, Limits, Role, TimeRules, Titles, UpgradePerson, upgrade_people};
use wms_db::rusqlite::{Connection, OptionalExtension};
use wms_metadata::model::Source;
use wms_pictures::ImageCache;

use super::go::{OldPerson, OldServer, OldTitle};
use super::keep::{TakeIn, take_in_found};
use super::{BringSource, Brought, Listed, Mark, Thing};
use crate::Error;
use crate::describe::store;
use crate::history_file::{BY_NAME, Kept, found_among};

/// What to take in, and where the old things are now.
pub struct GoPlan {
    /// The number here of each old library that came over, by its old number.
    pub libraries: HashMap<i64, i64>,
    /// For each old library that came over: each old folder and the folder it is now.
    pub folders: HashMap<i64, Vec<(String, String)>>,
    /// Whether people come over. Without them, nor does what they watched.
    pub people: bool,
    /// The old number of the administrator who carries on, and the hash of their new password.
    pub admin: (i64, String),
    /// Their name, when there is no old account to carry on with or people don't come over.
    pub admin_name: String,
    /// Whether what was watched, rated and listed comes over.
    pub history: bool,
    /// The old server's folder of pictures, and this server's store of them.
    pub pictures: (PathBuf, ImageCache),
}

/// How much came over.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GoReport {
    /// Accounts.
    pub people: usize,
    /// Titles of the old server that were found again.
    pub found: usize,
    /// Titles that weren't, so the scan looks them up anew.
    pub not_found: usize,
    /// Titles whose details came over.
    pub details: usize,
    /// Pictures that somebody chose and that couldn't be brought.
    pub pictures_left: usize,
    /// Titles watched, over all people.
    pub watched: i64,
    /// Places in titles.
    pub positions: i64,
    /// Likes and dislikes.
    pub ratings: i64,
    /// Lists and collections.
    pub lists: i64,
    /// People whose limits couldn't be read, or had a part with no match here, by name.
    pub limits_changed: Vec<String>,
}

/// An item of this server: its number and the number of the item it sits in.
type Here = (i64, Option<i64>);

/// The end of an old path below its library's folder, in the new one. Only text: nothing is opened.
fn moved(path: &str, folders: &[(String, String)]) -> Option<String> {
    let under = |root: &str| {
        let root = root.trim_end_matches(['/', '\\']);
        let rest = path.strip_prefix(root)?;
        rest.strip_prefix(['/', '\\']).map(|rest| (root.len(), rest))
    };
    let (_, rest, new) = folders
        .iter()
        .filter_map(|(old, new)| under(old).map(|(len, rest)| (len, rest, new)))
        .max_by_key(|(len, ..)| *len)?;
    Some(Path::new(new).join(rest).to_string_lossy().into_owned())
}

/// The kind of title here that an old one would be.
fn kind_of(t: &OldTitle) -> &'static str {
    match t.kind.as_str() {
        "show" => "show",
        "audio" | "cd-image" => "track",
        "book" => "book",
        "photo" => "photo",
        _ if t.show.is_some() => "episode",
        _ => "movie",
    }
}

/// The items here for the old titles, by (whether it is a show, the old number).
fn tie(c: &Connection, old: &OldServer, plan: &GoPlan) -> Result<HashMap<(bool, i64), Here>, Error> {
    let mut files: BTreeMap<String, Here> = BTreeMap::new();
    let mut q = c.prepare(
        "SELECT f.path, i.id, i.parent_id FROM media_files f JOIN items i ON i.id = f.item_id WHERE f.missing = 0",
    )?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        files.insert(r.get(0)?, (r.get(1)?, r.get(2)?));
    }
    let mut tied = HashMap::new();
    let mut loose: Vec<&OldTitle> = Vec::new();
    for t in &old.titles {
        let Some(folders) = plan.folders.get(&t.library) else { continue };
        if t.is_show {
            continue;
        }
        let at = moved(&t.path, folders).and_then(|path| {
            files.get(&path).copied().or_else(|| {
                // A disc that was a folder: its one title here is a file inside it.
                let inside = format!("{path}{}", std::path::MAIN_SEPARATOR);
                let mut all = files.range(inside.clone()..).take_while(|(p, _)| p.starts_with(&inside));
                let (_, first) = all.next()?;
                all.all(|(_, h)| h.0 == first.0).then_some(*first)
            })
        });
        match at {
            Some(here) => {
                tied.insert((false, t.id), here);
            }
            None => loose.push(t),
        }
    }
    // A show is the one its episodes are in.
    for t in old.titles.iter().filter(|t| !t.is_show) {
        let (Some(show), Some(&(_, Some(parent)))) = (t.show, tied.get(&(false, t.id))) else { continue };
        if tied.contains_key(&(true, show)) {
            continue;
        }
        let above: Option<(i64, String, Option<i64>)> = c
            .query_row("SELECT id, kind, parent_id FROM items WHERE id = ?1", [parent], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?;
        let id = match above {
            Some((_, kind, Some(up))) if kind == "season" => up,
            Some((id, kind, _)) if kind == "show" => id,
            _ => continue,
        };
        tied.insert((true, show), (id, None));
    }
    // The rest by number or name.
    loose.extend(old.titles.iter().filter(|t| t.is_show && plan.folders.contains_key(&t.library)));
    loose.retain(|t| !tied.contains_key(&(t.is_show, t.id)));
    let shows: HashMap<i64, &OldTitle> = old.titles.iter().filter(|t| t.is_show).map(|t| (t.id, t)).collect();
    let told: Vec<Kept> = loose.iter().map(|t| told(t, &shows)).collect();
    let seen = ("i.missing = 0 AND i.hidden = 0".to_owned(), Vec::new());
    for (t, (sure, ids)) in loose.iter().zip(found_among(c, seen, &told)?) {
        let [id] = ids[..] else { continue };
        // By its name alone it may be another one.
        if sure < BY_NAME {
            let parent = c.query_row("SELECT parent_id FROM items WHERE id = ?1", [id], |r| r.get(0))?;
            tied.insert((t.is_show, t.id), (id, parent));
        }
    }
    Ok(tied)
}

fn ids_of(t: &OldTitle) -> BTreeMap<String, String> {
    let mut ids = BTreeMap::new();
    super::add_id(&mut ids, &t.provider, &t.provider_id);
    ids
}

fn told(t: &OldTitle, shows: &HashMap<i64, &OldTitle>) -> Kept {
    let field = |name: &str| t.fields.get(name).cloned().unwrap_or_default();
    let show = t.show.and_then(|id| shows.get(&id));
    Kept {
        kind: kind_of(t).to_owned(),
        title: field("title"),
        year: field("year").parse().ok(),
        ids: ids_of(t),
        show: show.and_then(|s| s.fields.get("title").cloned()),
        show_ids: show.map(|s| ids_of(s)).unwrap_or_default(),
        season: t.season,
        number: t.episode,
        artist: Some(t.artist.clone()).filter(|a| !a.is_empty()),
        album: Some(t.album.clone()).filter(|a| !a.is_empty()),
        ..Kept::default()
    }
}

/// The picture to keep for an old one that somebody chose: a file beside the media, or a copy of one the old server
/// kept. Web addresses aren't fetched.
fn picture(value: &str, library: i64, plan: &GoPlan) -> Option<String> {
    if let Some(name) = value.strip_prefix("cache:") {
        wms_pictures::cache_reference(value).ok()?;
        let file = plan.pictures.0.join(name);
        let meta = file.symlink_metadata().ok()?;
        if !meta.is_file() || meta.len() > 32 << 20 {
            return None;
        }
        let bytes = std::fs::read(file).ok()?;
        return plan.pictures.1.put(&bytes).ok().map(|kept| kept.reference());
    }
    let path = moved(value, plan.folders.get(&library)?)?;
    let plain = !Path::new(&path).components().any(|c| matches!(c, std::path::Component::ParentDir));
    (plain && Path::new(&path).is_file()).then_some(path)
}

/// The fields that hold a picture.
const PICTURES: [&str; 4] = ["poster", "backdrop", "banner", "logo"];

/// Writes one title's old details over what the scan made of it. What a person locked or typed stays theirs.
fn details(c: &Connection, t: &OldTitle, item: i64, plan: &GoPlan, n: &mut GoReport) -> Result<(), Error> {
    // Only films, shows and episodes have details to keep.
    let Ok(mut here) = store::load(c, item) else { return Ok(()) };
    let mut changed = false;
    for (field, value) in &t.fields {
        let owned = t.locked.contains(*field) || t.edited.contains(*field);
        if !here.state.has_field(field) || matches!(*field, "season" | "episode") {
            continue;
        }
        // What the server picked by itself it can pick again.
        let value = match PICTURES.contains(field) {
            true if !owned => continue,
            true => match picture(value, t.library, plan) {
                Some(kept) => kept,
                None => {
                    n.pictures_left += 1;
                    continue;
                }
            },
            false => value.clone(),
        };
        if here.state.set_field(field, &value).is_err() {
            continue;
        }
        let source = match (owned, t.provider.is_empty()) {
            (true, _) => Source::You,
            (false, false) => Source::parse(&t.provider),
            (false, true) => Source::File,
        };
        here.state.meta.sources.insert((*field).to_owned(), source);
        changed = true;
    }
    let locks: Vec<&String> = t.locked.iter().filter(|f| here.state.has_field(f)).collect();
    for field in locks {
        here.state.meta.locks.insert(field.clone());
        changed = true;
    }
    if let Some((of, id)) = ids_of(t).into_iter().next() {
        here.state.provider = Some((Source::parse(&of), id));
        changed = true;
    }
    if changed {
        let country = store::default_country(c);
        store::save(c, &mut here, &country)?;
        n.details += 1;
    }
    Ok(())
}

/// A person's limits as this server keeps them, and whether anything of the old ones had no match. What can't be read
/// is replaced by what a new account of the kind has, which is strict.
fn limits(
    person: &OldPerson,
    role: Role,
    libraries: &HashMap<i64, i64>,
    tied: &HashMap<(bool, i64), Here>,
) -> (Option<Limits>, bool) {
    let strict = if role == Role::Adult { Role::Guest } else { role };
    if person.restrictions.trim().is_empty() {
        return (None, false);
    }
    let Ok(serde_json::Value::Object(a)) = serde_json::from_str(&person.restrictions) else {
        return (Some(Limits::of_role(strict)), true);
    };
    let mut lost = false;
    let mut l = Limits::of_role(role);
    let words = |v: Option<&serde_json::Value>| -> Vec<String> {
        v.and_then(|v| v.as_array()).into_iter().flatten().filter_map(|w| w.as_str().map(str::to_owned)).collect()
    };
    let numbers = |key: &str| -> Vec<i64> {
        a.get(key).and_then(|v| v.as_array()).into_iter().flatten().filter_map(serde_json::Value::as_i64).collect()
    };
    let age = |v: Option<&serde_json::Value>, unrated: bool| match v.and_then(serde_json::Value::as_i64) {
        Some(n) if n >= 0 => Some(AgeLimit { age: u8::try_from(n).unwrap_or(u8::MAX).min(21), unrated }),
        _ => None,
    };
    let unrated = |m: &serde_json::Map<String, serde_json::Value>| m.get("allowUnrated") == Some(&true.into());
    // One without a word on the age keeps the strict one of its kind.
    if a.contains_key("maxAge") {
        l.ages = age(a.get("maxAge"), unrated(&a));
    }
    l.kinds = KindAges::default();
    for (kind, k) in a.get("kinds").and_then(|k| k.as_object()).into_iter().flatten() {
        let Some(k) = k.as_object() else { continue };
        let limit = age(k.get("maxAge"), unrated(k)).or(Some(AgeLimit { age: 21, unrated: true }));
        match kind.as_str() {
            "film" => l.kinds.film = limit,
            "tv" => l.kinds.tv = limit,
            "game" => l.kinds.game = limit,
            "music" => l.kinds.music = limit,
            "book" => l.kinds.book = limit,
            _ => lost = true,
        }
    }
    let allowed = numbers("libraries");
    // The old server read an empty list as every library; here it is none.
    l.libraries = (!allowed.is_empty()).then(|| allowed.iter().filter_map(|id| libraries.get(id).copied()).collect());
    let only = words(a.get("onlyGenres"));
    l.only_genres = (!only.is_empty()).then_some(only);
    l.blocked_genres = words(a.get("blockGenres"));
    l.blocked_tags = words(a.get("blockTags"));
    let mut titles = |items: &str, shows: &str, lists: &str| {
        let mut all = Titles::default();
        let mut wanted: Vec<(bool, i64)> = numbers(items).into_iter().map(|id| (false, id)).collect();
        wanted.extend(numbers(shows).into_iter().map(|id| (true, id)));
        // Collections get new numbers here, so a limit by collection doesn't come over.
        lost |= !numbers(lists).is_empty();
        for key in wanted {
            match tied.get(&key) {
                Some(&(id, _)) if key.0 => {
                    all.shows.insert(id);
                }
                Some(&(id, _)) => {
                    all.items.insert(id);
                }
                None => lost = true,
            }
        }
        all
    };
    l.allowed = titles("allowItems", "allowShows", "allowCollections");
    l.blocked = titles("blockItems", "blockShows", "blockCollections");
    let on = |key: &str| a.get(key) == Some(&true.into());
    if ["liveTv", "libraryChannels", "tunerChannels"].iter().any(|k| a.contains_key(*k)) {
        let live = on("liveTv");
        l.channels = Some(Channels { library: live && on("libraryChannels"), tuner: live && on("tunerChannels") });
    }
    // What the old server didn't have stays as a new account of the kind starts.
    let mut off: BTreeSet<Feature> =
        l.off.iter().copied().filter(|f| matches!(f, Feature::SeePlaces | Feature::Activity)).collect();
    for word in words(a.get("off")) {
        let word = match word.as_str() {
            "remote" => "away",
            "syncplay" => "watchParties",
            other => other,
        };
        match Feature::ALL.into_iter().find(|f| f.word() == word) {
            Some(f) => {
                off.insert(f);
            }
            None => lost = true,
        }
    }
    if role != Role::Adult && !words(a.get("on")).iter().any(|w| w == "editProfile") {
        off.insert(Feature::EditProfile);
    }
    l.off = off;
    if let Some(t) = a.get("time").and_then(|t| t.as_object()) {
        let minutes = |key: &str| t.get(key).and_then(serde_json::Value::as_u64).and_then(|n| u16::try_from(n).ok());
        let clock = |key: &str| t.get(key).and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(str::to_owned);
        l.time = Some(TimeRules {
            school_day_minutes: minutes("schoolDayMinutes").unwrap_or_default(),
            weekend_minutes: minutes("weekendMinutes").unwrap_or_default(),
            from: clock("from"),
            school_night_until: clock("schoolNightUntil"),
            weekend_until: clock("weekendUntil"),
            ..TimeRules::default()
        });
    } else {
        l.time = None;
    }
    l.kept_on_device = on("pinToLeave");
    (Some(l), lost)
}

fn role_of(p: &OldPerson) -> Role {
    match p.kind.as_str() {
        _ if p.admin => Role::Admin,
        "adult" | "" => Role::Adult,
        "kids" => Role::Kids,
        _ => Role::Guest,
    }
}

/// Takes everything in, in one transaction that is the caller's. It fails as a whole.
fn take_go(c: &Connection, old: &OldServer, plan: &GoPlan) -> Result<GoReport, Error> {
    let mut n = GoReport::default();
    let tied = tie(c, old, plan)?;
    n.found = tied.len();
    n.not_found = old.titles.iter().filter(|t| plan.libraries.contains_key(&t.library)).count().saturating_sub(n.found);

    // The one who carries on first; then everybody else, locked until given a password.
    let (admin_id, hash) = &plan.admin;
    let chosen = old.people.iter().find(|p| p.id == *admin_id && p.admin);
    let mut people = vec![UpgradePerson {
        name: chosen.map_or_else(|| plan.admin_name.clone(), |p| p.name.clone()),
        display_name: chosen.map(|p| p.display_name.clone()),
        role: Role::Admin,
        show_username: chosen.is_some_and(|p| p.show_username),
        password_hash: Some(hash.clone()),
        limits: None,
    }];
    let mut old_ids = vec![chosen.map(|p| p.id)];
    let others = old.people.iter().filter(|p| plan.people && Some(p.id) != chosen.map(|p| p.id));
    for p in others {
        let role = role_of(p);
        let (limits, lost) = limits(p, role, &plan.libraries, &tied);
        if lost && role != Role::Admin {
            n.limits_changed.push(p.name.clone());
        }
        people.push(UpgradePerson {
            name: p.name.clone(),
            display_name: Some(p.display_name.clone()),
            role,
            show_username: p.show_username,
            password_hash: None,
            limits,
        });
        old_ids.push(Some(p.id));
    }
    let accounts = upgrade_people(c, &people)?;
    n.people = accounts.len();

    for t in &old.titles {
        if let Some(&(item, _)) = tied.get(&(t.is_show, t.id)) {
            details(c, t, item, plan, &mut n)?;
        }
    }

    // The collections that were everybody's come with the libraries; the rest with what people did.
    let person_at: HashMap<i64, usize> =
        old_ids.iter().enumerate().filter_map(|(at, id)| id.map(|id| (id, at))).collect();
    let mut brought = Brought {
        source: BringSource::List,
        people: vec![String::new(); accounts.len()],
        names_missing: false,
        things: Vec::new(),
        marks: Vec::new(),
        lists: Vec::new(),
    };
    let mut here: Vec<Vec<i64>> = Vec::new();
    let mut thing_at: HashMap<(bool, i64), usize> = HashMap::new();
    let mut thing = |key: (bool, i64), brought: &mut Brought| -> Option<usize> {
        let &(item, _) = tied.get(&key)?;
        Some(*thing_at.entry(key).or_insert_with(|| {
            brought.things.push(Thing::default());
            here.push(vec![item]);
            here.len() - 1
        }))
    };
    let mut marks: BTreeMap<(usize, usize), Mark> = BTreeMap::new();
    if plan.history {
        let now = crate::now();
        for &(person, item, seconds, watched, at) in &old.progress {
            let (Some(&p), Some(t)) = (person_at.get(&person), thing((false, item), &mut brought)) else { continue };
            let m = marks.entry((p, t)).or_default();
            m.watched = watched;
            m.plays = i64::from(watched);
            m.position_ms = if watched { 0 } else { (seconds.clamp(0.0, 1e9) * 1000.0) as i64 };
            m.at = Some(at.clamp(0, now)).filter(|at| *at > 0);
        }
        for &(person, item, value) in &old.reactions {
            let (Some(&p), Some(t)) = (person_at.get(&person), thing((false, item), &mut brought)) else { continue };
            let m = marks.entry((p, t)).or_default();
            m.liked = value > 0;
            m.disliked = value < 0;
        }
    }
    for list in &old.lists {
        let owner = person_at.get(&list.owner).copied();
        if !list.shared && (owner.is_none() || !plan.history) {
            continue;
        }
        let mut things: Vec<usize> = list.items.iter().filter_map(|id| thing((false, *id), &mut brought)).collect();
        things.extend(list.shows.iter().filter_map(|id| thing((true, *id), &mut brought)));
        match owner {
            Some(p) if list.watch_later => {
                for t in things {
                    marks.entry((p, t)).or_default().later = true;
                }
            }
            _ if list.watch_later => {}
            _ if !things.is_empty() => {
                let person = if list.shared { None } else { owner };
                brought.lists.push(Listed { person, name: list.name.clone(), things });
            }
            _ => {}
        }
    }
    brought.marks = marks.into_iter().map(|((p, t), m)| (p, t, m)).collect();
    let take = TakeIn {
        accounts: accounts.iter().map(|id| Some(*id)).collect(),
        made: Vec::new(),
        watched: true,
        positions: true,
        ratings: true,
        lists: true,
    };
    let counts = take_in_found(c, accounts[0], &brought, &take, &here)?;
    (n.watched, n.positions, n.ratings, n.lists) = (counts.watched, counts.positions, counts.ratings, counts.lists);
    // This isn't something to take back on its own: the whole import was the setting up.
    c.execute("DELETE FROM brought_changes", [])?;
    c.execute("DELETE FROM brought", [])?;
    Ok(n)
}

impl crate::Library {
    /// Takes an earlier server's data in and ends the import, all of it or nothing. `last` are the settings to write
    /// with it.
    pub async fn take_go(
        &self,
        old: std::sync::Arc<OldServer>,
        plan: GoPlan,
        last: Vec<(&'static str, String)>,
    ) -> Result<GoReport, Error> {
        let write = self.db.write(move |tx| {
            let report = take_go(tx, &old, &plan)?;
            wms_core::upgrade_finish(tx, &last)?;
            Ok::<_, Error>(report)
        });
        write.await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn an_old_path_is_found_below_the_folder_that_replaces_its_library_folder() {
        let folders = vec![("/old/films/".to_owned(), "/new".to_owned()), ("/old/filmsx".to_owned(), "/x".to_owned())];
        assert_eq!(moved("/old/films/A/b.mp4", &folders).unwrap(), "/new/A/b.mp4");
        assert_eq!(moved("/old/filmsx/b.mp4", &folders).unwrap(), "/x/b.mp4");
        assert_eq!(moved("/elsewhere/b.mp4", &folders), None);
    }

    #[test]
    fn limits_that_cannot_be_read_become_strict() {
        let person = |restrictions: &str| OldPerson { restrictions: restrictions.into(), ..OldPerson::default() };
        let none = (HashMap::new(), HashMap::new());
        let of = |r: &str, role| limits(&person(r), role, &none.0, &none.1);
        assert_eq!(of("{broken", Role::Kids), (Some(Limits::of_role(Role::Kids)), true));
        assert_eq!(of("{broken", Role::Adult), (Some(Limits::of_role(Role::Guest)), true));
        let (kids, lost) = of(r#"{"maxAge":12,"libraries":[99],"off":["remote","nothing"]}"#, Role::Kids);
        let kids = kids.unwrap();
        assert!(lost);
        assert_eq!(kids.ages, Some(AgeLimit { age: 12, unrated: false }));
        // A library that didn't come over leaves no way to everything.
        assert_eq!(kids.libraries, Some(BTreeSet::new()));
        assert!(kids.off.contains(&Feature::Away) && kids.off.contains(&Feature::EditProfile));
    }
}
