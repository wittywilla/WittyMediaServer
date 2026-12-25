// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The library, as modules read and change it through the Host API: the module host asks here once it knows the
//! module may.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::OnceLock,
    sync::atomic::{AtomicU64, Ordering},
};

use jiff::Timestamp;
use wms_core::{Core, LibraryDraft, LibraryKind, Limits, Role};
use wms_library::{Asked, BesidePatterns, Edit, Entry, ListsOf, Marks, Told, ToldExtra, ToldFacet, ToldSort, Watched};
use wms_modules::{
    Answer, Catalogue, FacetCounts, Found, ItemsAsked, LibraryPlace, ModuleProblem, Person, Place, ScanAsker, SortBy,
    host_api::{
        Item, ItemCollection, ItemDetail, ItemDetailSource, ItemExtra, ItemExtraKind, ItemFile, ItemMarkers, ItemPatch,
        ItemPictures, ItemShow, ItemWatched, Library, LibraryEntry, LibraryScan, MarkerFrom, MarkerSpan, RatingValue,
    },
};

use crate::module_host::{problem, unread};

/// The most files told of one disc folder.
const MOST_FILES: usize = 5000;

fn unlisted() -> ModuleProblem {
    let why = "the name isn't one the module's beside list allows";
    ModuleProblem::new(403, "WM2010", "Not a file the module may write", why)
}

/// What went wrong beside an item. A read answers as for what isn't there, so it tells nothing of the folder.
fn beside(reading: bool) -> impl FnOnce(wms_library::Error) -> ModuleProblem {
    move |e| match e {
        wms_library::Error::NotFound => ModuleProblem::new(404, "WM4001", "It isn't there", "there is no such file"),
        wms_library::Error::Invalid { .. } if reading => {
            ModuleProblem::new(404, "WM4001", "It isn't there", "there is no such file")
        }
        wms_library::Error::Invalid { .. } => unlisted(),
        wms_library::Error::Conflict(why) => ModuleProblem::new(409, "WM4035", "The file isn't the module's", why),
        other => unread(other),
    }
}

/// The library for modules.
pub struct Shelves {
    core: Core,
    db: wms_core::Db,
    library: wms_library::Library,
    /// Where the pictures modules give are kept.
    pictures: PathBuf,
    /// Makes the names of new pictures differ.
    made: AtomicU64,
    /// Looks a title up again.
    again: OnceLock<Box<dyn Fn(i64, i64) + Send + Sync>>,
}

/// A library's or an item's number. What isn't one names nothing.
fn number(id: &str) -> Option<i64> {
    id.parse().ok().filter(|n| *n > 0)
}

fn missing(what: &str, id: &str) -> ModuleProblem {
    ModuleProblem::new(404, "WM4001", "It isn't there", format!("there is no {what} {id:?}"))
}

/// What the library says, about the item or library named.
fn of(what: &'static str, id: &str) -> impl FnOnce(wms_library::Error) -> ModuleProblem {
    let id = id.to_owned();
    move |e| match e {
        wms_library::Error::NotFound => missing(what, &id),
        wms_library::Error::Invalid { message, .. } => ModuleProblem::mismatch(message),
        other => unread(other),
    }
}

/// The most of a description a module is told, in characters.
const MOST_OVERVIEW: usize = 10_000;

fn time(seconds: i64) -> Option<Timestamp> {
    Timestamp::from_second(seconds).ok()
}

/// When the scan found a file last changed. None where it didn't see it.
fn changed(nanos: i64) -> Option<Timestamp> {
    (nanos > 0).then(|| Timestamp::from_nanosecond(nanos.into()).ok()).flatten()
}

#[allow(clippy::cast_precision_loss, reason = "a title is far shorter than 2^52 milliseconds")]
fn seconds(ms: i64) -> f64 {
    ms as f64 / 1000.0
}

/// The media type of a file, for the few a module asks by; the rest are bytes.
fn mime(name: &str) -> Option<String> {
    let ext = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    let word = match ext.as_str() {
        "mkv" => "video/x-matroska",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "ts" | "m2ts" => "video/mp2t",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "m4a" | "m4b" => "audio/mp4",
        "ogg" | "opus" => "audio/ogg",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "epub" => "application/epub+zip",
        "cbz" => "application/vnd.comicbook+zip",
        "iso" => "application/x-iso9660-image",
        _ => return None,
    };
    Some(word.into())
}

/// The files in a disc's folder, by their path in it, in order. Links aren't followed: one could lead out of it.
fn inside(folder: &Path) -> Vec<(String, PathBuf, i64, Option<Timestamp>)> {
    let (mut found, mut left) = (Vec::new(), vec![(String::new(), folder.to_owned())]);
    while let Some((at, dir)) = left.pop() {
        let Ok(files) = std::fs::read_dir(&dir) else { continue };
        for f in files.flatten() {
            let (Ok(kind), Some(name)) = (f.file_type(), f.file_name().to_str().map(str::to_owned)) else { continue };
            let path = if at.is_empty() { name } else { format!("{at}/{name}") };
            if kind.is_dir() && path.matches('/').count() < 8 {
                left.push((path, f.path()));
            } else if kind.is_file() && found.len() < MOST_FILES {
                let known = f.metadata().ok();
                let size = known.as_ref().map_or(0, |m| i64::try_from(m.len()).unwrap_or(i64::MAX));
                let modified = known.and_then(|m| Timestamp::try_from(m.modified().ok()?).ok());
                found.push((path, f.path(), size, modified));
            }
        }
    }
    found.sort();
    found
}

/// A camera's clock as a moment: by what it noted of its zone, or by the computer's own. Never by the zone chosen for the
/// server: a module turns it back into the camera's clock with the computer's.
fn moment(taken: &str) -> Option<Timestamp> {
    let clock = || taken.parse::<jiff::civil::DateTime>().ok()?.to_zoned_datetime(jiff::tz::TimeZone::system()).ok();
    taken.parse().ok().or_else(|| clock().map(|z| z.timestamp()))
}

/// The folder a file is in, by its path in the library's folder that holds it, with `/` between names; empty at the top.
/// None when it is in none of them.
fn folder_in(folders: &[PathBuf], file: &Path) -> Option<String> {
    let inside = |f: &PathBuf| file.parent()?.strip_prefix(f).ok().map(Path::to_owned);
    // Of two folders of a library, one in the other, the nearest is the one it was found under.
    let shortest = folders.iter().filter_map(inside).min_by_key(|p| p.components().count())?;
    Some(shortest.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
}

/// Whether what the scan found may be a disc's folder: the disk is only asked about what isn't plainly a file.
fn may_be_folder(path: &Path) -> bool {
    let plain = |e: &std::ffi::OsStr| {
        e.to_str().is_some_and(|e| (2..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric()))
            && !e.to_string_lossy().chars().all(|c| c.is_ascii_digit())
    };
    !path.extension().is_some_and(plain)
}

/// An item's files as a module is told of them, where each is, and what the item is on disk. Asks the disk, so it
/// runs where waiting is allowed.
fn files(of: Vec<(String, i64, i64)>) -> (Vec<ItemFile>, Vec<Place>, Option<ItemDetailSource>) {
    let (mut told, mut places, mut source) = (Vec::new(), Vec::new(), None);
    let mut add = |path: String, at: PathBuf, size: i64, modified: Option<Timestamp>| {
        let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
        let index = i64::try_from(told.len()).unwrap_or(i64::MAX);
        told.push(ItemFile { index, mime: mime(&name), name, path, folder: None, size, modified });
        places.push(Place { path: at, offset: 0 });
    };
    // The folder that holds all of an item of several files: each is told by its path in it.
    let mut held: Option<PathBuf> = None;
    for (path, ..) in &of {
        let dir = Path::new(path).parent().unwrap_or(Path::new(""));
        let mut common = held.unwrap_or_else(|| dir.to_owned());
        while !dir.starts_with(&common) && common.pop() {}
        held = Some(common);
    }
    let held = held.unwrap_or_default();
    for (path, size, modified) in of {
        let at = PathBuf::from(&path);
        if may_be_folder(&at) && at.is_dir() {
            source = Some(ItemDetailSource::DiscFolder);
            inside(&at).into_iter().for_each(|(path, at, size, modified)| add(path, at, size, modified));
            continue;
        }
        let inside = at.strip_prefix(&held).unwrap_or(&at);
        let name = inside.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
        let image = at.extension().is_some_and(|e| ["iso", "img"].iter().any(|i| e.eq_ignore_ascii_case(i)));
        source = Some(if image { ItemDetailSource::DiscImage } else { ItemDetailSource::File });
        // A plain file is told as the scan found it: the disk may sleep, so it isn't asked.
        add(name, at, size, changed(modified));
    }
    (told, places, source)
}

/// Whom something is told: whose lists they may hear of, and the limits they are held to.
type TellTo = (ListsOf, Option<Limits>);

/// What a page of titles has besides itself, asked for once for the whole page.
#[derive(Default)]
struct Beside {
    /// The shows its episodes are of.
    shows: HashMap<i64, Told>,
    /// Intros and credits.
    marks: HashMap<i64, Marks>,
    /// The lists its titles, and their shows, were put in.
    lists: HashMap<i64, Vec<(i64, String)>>,
    /// Their trailers and other extras.
    extras: HashMap<i64, Vec<ToldExtra>>,
}

impl Beside {
    fn lists_with(&self, item: i64) -> Vec<ItemCollection> {
        let all = self.lists.get(&item).map(Vec::as_slice).unwrap_or_default();
        all.iter().map(|(id, name)| ItemCollection { id: id.to_string(), name: name.clone() }).collect()
    }

    /// What is known about a title.
    fn detail(&self, t: &Told) -> ItemDetail {
        let marks = self.marks.get(&t.id).copied().unwrap_or_default();
        let markers = ItemMarkers {
            intro: marks.intro.map(|(from, to)| MarkerSpan { from: seconds(from), to: seconds(to) }),
            credits: marks.credits.map(|from| MarkerFrom { from: seconds(from) }),
        };
        let episode = t.kind == "episode";
        let show = t.show.and_then(|s| self.shows.get(&s)).map(|s| ItemShow {
            id: s.id.to_string(),
            title: s.title.clone(),
            sort_title: Some(s.sort_title.clone()),
            network: s.network.clone(),
            genres: s.genres.clone(),
            rating: s.certificate.clone(),
            collections: self.lists_with(s.id),
            providers: s.ids.clone(),
        });
        ItemDetail {
            genres: t.genres.clone(),
            network: t.network.clone().or_else(|| show.as_ref().and_then(|s| s.network.clone())),
            studio: t.studio.clone(),
            overview: t.overview.as_ref().map(|o| o.chars().take(MOST_OVERVIEW).collect()),
            taken: t.taken.as_deref().and_then(moment),
            aired: t.released.clone(),
            year: t.year,
            certificate: t.certificate.clone(),
            min_age: t.min_age,
            score: t.rating,
            runtime: t.runtime_ms.map(seconds),
            show,
            season: if episode { t.season } else { t.number.filter(|_| t.kind == "season") },
            episode: t.number.filter(|_| episode),
            episode_end: t.number_end.filter(|e| episode && Some(*e) != t.number),
            special: (episode && t.season.is_some()).then_some(t.season == Some(0)),
            collections: self.lists_with(t.id),
            sort_title: Some(t.sort_title.clone()),
            missing: Some(t.missing),
            markers: (markers != ItemMarkers::default()).then_some(markers),
            providers: t.ids.clone(),
            extras: self.extras.get(&t.id).map(|all| all.iter().map(extra).collect()).unwrap_or_default(),
            ..ItemDetail::default()
        }
    }
}

/// An extra as a module is told of it.
fn extra(e: &ToldExtra) -> ItemExtra {
    ItemExtra {
        id: e.id.to_string(),
        kind: match e.kind.as_str() {
            "trailer" => ItemExtraKind::Trailer,
            "featurette" => ItemExtraKind::Featurette,
            "behind-the-scenes" => ItemExtraKind::BehindTheScenes,
            "deleted-scene" => ItemExtraKind::DeletedScene,
            "interview" => ItemExtraKind::Interview,
            "short" => ItemExtraKind::Short,
            _ => ItemExtraKind::Other,
        },
        title: e.title.clone(),
        runtime: e.runtime_ms.map(seconds),
        min_age: e.min_age,
    }
}

/// What the module host is told of an item, without what the disk has to be asked for.
fn item(t: &Told) -> Item {
    let id = t.id.to_string();
    let picture = |roles: &[&str], kind: &str| {
        roles.iter().any(|r| t.pictures.iter().any(|p| p == r)).then(|| format!("{id}-{kind}"))
    };
    let pictures = ItemPictures {
        poster: picture(&["poster", "cover"], "poster"),
        backdrop: picture(&["backdrop"], "backdrop"),
        logo: picture(&["logo"], "logo"),
        thumbnail: picture(&["thumbnail"], "thumbnail"),
    };
    Item {
        library: t.library.to_string(),
        kind: t.kind.clone(),
        module: t.identified_by.clone(),
        module_kind: t.module_kind.clone(),
        title: t.title.clone(),
        year: t.year,
        added: time(t.added_at),
        pictures: (pictures != ItemPictures::default()).then_some(pictures),
        parent: t.parent.map(|p| p.to_string()),
        fields: t.fields.clone(),
        tags: t.tags.clone(),
        updated_at: time(t.updated_at),
        play_route: t.play_route.clone(),
        id,
        ..Item::default()
    }
}

/// The facet of a name a module asks by.
fn facet(name: &str) -> Result<ToldFacet, ModuleProblem> {
    ToldFacet::named(name)
        .ok_or_else(|| ModuleProblem::new(400, "WM4052", "No such facet", format!("{name:?} isn't a facet")))
}

impl Shelves {
    /// What a module asks for, as the library is asked, with whose lists it may be told of. None: nothing can fit.
    async fn asked(&self, q: ItemsAsked) -> Result<Option<(Asked, ListsOf)>, ModuleProblem> {
        let library = match q.library.as_deref().map(number) {
            Some(None) => return Ok(None),
            l => l.flatten(),
        };
        // A reaction is someone's: without a person nothing has it.
        let reaction = match (q.reaction, q.person) {
            (Some(value), Some(person)) => Some((person, value)),
            (Some(_), None) => return Ok(None),
            (None, _) => None,
        };
        let wanted =
            q.wanted.into_iter().map(|(n, v)| Ok::<_, ModuleProblem>((facet(&n)?, v))).collect::<Result<_, _>>()?;
        let (limits, lists) = self.asker(q.person).await?;
        let asked = Asked {
            limits,
            library,
            kind: q.kind,
            library_kind: q.library_kind,
            min_score: q.min_score,
            sort: q.sort.map(|s| match s {
                SortBy::Title => ToldSort::Title,
                SortBy::Added => ToldSort::Added,
                SortBy::Year => ToldSort::Year,
                SortBy::Score => ToldSort::Score,
            }),
            desc: q.desc,
            skip: q.skip,
            words: q.words,
            ids: q.ids.map(|ids| ids.iter().filter_map(|i| number(i)).collect()),
            after: q.after.as_deref().and_then(number),
            limit: q.limit,
            reaction,
            wanted,
            module: q.module.map(|m| (m, q.held.iter().filter_map(|l| number(l)).collect())),
            module_kind: q.module_kind,
            told_of: q.told_of,
        };
        Ok(Some((asked, lists)))
    }

    /// The library over the server's own. The pictures modules give are kept in `pictures`.
    pub fn new(core: Core, db: wms_core::Db, library: wms_library::Library, pictures: PathBuf) -> Shelves {
        library.keep_module_pictures_in(pictures.clone());
        Shelves { core, db, library, pictures, made: AtomicU64::new(0), again: OnceLock::new() }
    }

    /// What looks a title up again, given its library and its number. Told once, when there is a scan to do it.
    pub fn look_again_with(&self, again: impl Fn(i64, i64) + Send + Sync + 'static) {
        let _ = self.again.set(Box::new(again));
    }

    async fn limits(&self, person: Option<i64>) -> Result<Option<Limits>, ModuleProblem> {
        match person {
            None => Ok(None),
            Some(p) => Ok(Some(self.core.account_for_server(p).await.map_err(problem)?.1)),
        }
    }

    /// Whose lists a module is told of: those of the person it asks for, or what the server's own people share.
    async fn asker(&self, person: Option<i64>) -> Result<(Option<Limits>, ListsOf), ModuleProblem> {
        let limits = self.limits(person).await?;
        let lists = match (person, &limits) {
            (Some(account), Some(l)) => ListsOf::Person { account, blocked: l.blocked.collections.clone() },
            _ => ListsOf::Server,
        };
        Ok((limits, lists))
    }

    /// What this page of titles has besides itself, with one question for each kind of thing.
    async fn beside(&self, all: &[Told], (lists, limits): TellTo) -> Result<Beside, ModuleProblem> {
        let mut shows: Vec<i64> = all.iter().filter_map(|t| t.show.filter(|s| *s != t.id)).collect();
        shows.sort_unstable();
        shows.dedup();
        let ids: Vec<i64> = all.iter().map(|t| t.id).collect();
        let listed = ids.iter().chain(&shows).copied().collect();
        let limit = shows.len();
        // Whoever may see an episode may see its show: limits look at both.
        let asked = Asked { ids: Some(shows), limit, ..Asked::default() };
        let shows = if limit > 0 { self.library.told(asked).await.map_err(unread)? } else { vec![] };
        Ok(Beside {
            extras: self.library.extras_told(ids.clone(), limits).await.map_err(unread)?,
            shows: shows.into_iter().map(|s| (s.id, s)).collect(),
            marks: self.library.intro_and_credits(ids).await.map_err(unread)?,
            lists: self.library.lists_with(listed, lists).await.map_err(unread)?,
        })
    }

    /// The items for these titles, each with where its files are.
    async fn items_of(&self, all: Vec<Told>, detail: Option<TellTo>) -> Result<Vec<(Item, Vec<Place>)>, ModuleProblem> {
        let beside = match detail {
            Some(to) => Some(self.beside(&all, to).await?),
            None => None,
        };
        let on_disk: Vec<_> = all.iter().map(|t| t.files.clone()).collect();
        let on_disk = tokio::task::spawn_blocking(move || on_disk.into_iter().map(files).collect::<Vec<_>>())
            .await
            .map_err(|e| {
                ModuleProblem::new(
                    500,
                    "WM3004",
                    "The server couldn't do that. Try again, or check Settings, Logs.",
                    e.to_string(),
                )
            })?;
        let mut folders: HashMap<i64, Vec<PathBuf>> = HashMap::new();
        for library in all.iter().map(|t| t.library) {
            if let std::collections::hash_map::Entry::Vacant(unknown) = folders.entry(library) {
                let held = self.core.library_for_server(library).await.map(|l| l.folders).unwrap_or_default();
                unknown.insert(held.into_iter().map(PathBuf::from).collect());
            }
        }
        let mut out = Vec::with_capacity(all.len());
        for (t, (mut files, places, source)) in all.iter().zip(on_disk) {
            let mut item = item(t);
            for (file, place) in files.iter_mut().zip(&places) {
                file.folder = folders.get(&t.library).and_then(|of| folder_in(of, &place.path));
            }
            item.files = files;
            item.detail = beside.as_ref().map(|b| ItemDetail { source, ..b.detail(t) });
            out.push((item, places));
        }
        Ok(out)
    }

    /// Takes the files of pictures away that no item has any more.
    async fn forget(&self, locations: Vec<String>) {
        let ours: Vec<PathBuf> =
            locations.into_iter().map(PathBuf::from).filter(|p| p.starts_with(&self.pictures)).collect();
        for path in ours {
            if let Err(error) = tokio::fs::remove_file(&path).await
                && error.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(path = %path.display(), %error, "a module's old picture couldn't be removed");
            }
        }
    }
}

/// How many items each library has, by its number. One with none isn't there.
pub(crate) async fn item_counts(db: &wms_core::Db) -> Result<BTreeMap<i64, i64>, ModuleProblem> {
    let read = |c: &wms_db::rusqlite::Connection| -> Result<BTreeMap<i64, i64>, wms_library::Error> {
        let mut q = c.prepare_cached("SELECT library_id, count(*) FROM items GROUP BY library_id")?;
        Ok(q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
    };
    db.read(read).await.map_err(unread)
}

/// A library as modules are told of it. The server reads no `.nfo` files for them; the module host says whether it is
/// being scanned.
pub(crate) fn told_library(l: wms_core::Library, items: &BTreeMap<i64, i64>) -> Library {
    Library {
        id: l.id.to_string(),
        name: l.name,
        kind: l.kind.word().into(),
        read_nfo: false,
        paths: l.folders,
        created_at: time(l.created_at).unwrap_or(Timestamp::UNIX_EPOCH),
        last_scan_at: None,
        item_count: items.get(&l.id).copied().unwrap_or(0),
        scanning: false,
        // Left out: whether the person asking may add files isn't worked out here.
        may_add: None,
    }
}

impl wms_modules::Library for Shelves {
    fn item<'a>(
        &'a self,
        id: &'a str,
        person: Option<&'a Person>,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Found>, ModuleProblem>> + Send + 'a>> {
        Box::pin(async move {
            let Some(number) = number(id) else { return Ok(None) };
            let person = person.map(|p| wms_modules::account(&p.id)).transpose()?;
            let (limits, lists) = self.asker(person).await?;
            let asked = Asked { limits: limits.clone(), ids: Some(vec![number]), limit: 1, ..Asked::default() };
            let all = self.library.told(asked).await.map_err(unread)?;
            let (identified_by, own_kind) = match all.first() {
                Some(t) => (t.identified_by.clone(), t.own_kind.clone()),
                None => (None, String::new()),
            };
            let found = self.items_of(all, Some((lists, limits))).await?.pop();
            // Who holds its library, the module host knows itself.
            Ok(found.map(|(item, places)| Found { item, own_kind, places, identified_by, holder: None }))
        })
    }

    fn credits<'a>(
        &'a self,
        id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Option<(f64, f64)>, ModuleProblem>> + Send + 'a>> {
        Box::pin(async move {
            let Some(number) = number(id) else { return Ok(None) };
            let (limits, _) = self.asker(None).await?;
            let asked = Asked { limits, ids: Some(vec![number]), limit: 1, ..Asked::default() };
            let runtime = self.library.told(asked).await.map_err(unread)?.first().and_then(|t| t.runtime_ms);
            let info = self.library.wittyinfo_playback(number).await.map_err(unread)?;
            let merged = self.library.merged_markers(number, &info, runtime).await.map_err(unread)?;
            let marked = merged.one(wms_scan::markers::Kind::Credits);
            Ok(marked.filter(|m| m.end_ms > m.start_ms).map(|m| (seconds(m.start_ms), seconds(m.end_ms))))
        })
    }
}

impl Catalogue for Shelves {
    fn items(&self, q: ItemsAsked) -> Answer<'_, Vec<Item>> {
        Box::pin(async move {
            let detail = q.detail;
            let Some((asked, lists)) = self.asked(q).await? else { return Ok(vec![]) };
            let limits = asked.limits.clone();
            let all = self.library.told(asked).await.map_err(unread)?;
            Ok(self.items_of(all, detail.then_some((lists, limits))).await?.into_iter().map(|(item, _)| item).collect())
        })
    }

    fn facets(&self, q: ItemsAsked, by: Vec<String>) -> Answer<'_, FacetCounts> {
        Box::pin(async move {
            let by = by.iter().map(|n| facet(n)).collect::<Result<Vec<_>, _>>()?;
            let Some((asked, _)) = self.asked(q).await? else { return Ok((0, vec![Vec::new(); by.len()])) };
            self.library.told_facets(asked, by).await.map_err(unread)
        })
    }

    fn reactions(&self, person: i64, items: Vec<String>) -> Answer<'_, Vec<i64>> {
        Box::pin(async move {
            let ids: Vec<i64> = items.iter().map(|i| number(i).unwrap_or(-1)).collect();
            let found = self.library.reactions_of(person, ids.clone()).await.map_err(unread)?;
            Ok(ids.iter().map(|i| found.get(i).copied().unwrap_or(0)).collect())
        })
    }

    fn set_reaction(&self, person: i64, item: String, value: i64) -> Answer<'_, ()> {
        Box::pin(async move {
            let id = number(&item).ok_or_else(|| missing("item", &item))?;
            // As over the server's own route: a guest keeps nothing.
            let (account, _) = self.core.account_for_server(person).await.map_err(problem)?;
            if account.role == Role::Guest {
                let why = "a guest's account keeps no likes";
                return Err(ModuleProblem::new(403, "WM2003", "Not for this person", why));
            }
            self.library.set_reaction_of(person, id, value).await.map_err(of("item", &item))
        })
    }

    fn watched(&self, items: Vec<String>, people: Vec<i64>) -> Answer<'_, Vec<Vec<ItemWatched>>> {
        Box::pin(async move {
            let ids = items.iter().map(|i| number(i).unwrap_or(-1)).collect();
            let all = self.library.watched(ids, people.clone()).await.map_err(unread)?;
            let one = |(person, w): (&i64, Watched)| ItemWatched {
                person: person.to_string(),
                done: w.done,
                position: (w.position_ms > 0).then(|| seconds(w.position_ms)),
                at: w.at.and_then(time),
            };
            Ok(all.into_iter().map(|w| people.iter().zip(w).map(one).collect()).collect())
        })
    }

    fn set_watched(&self, person: i64, item: String, position: Option<f64>, done: Option<bool>) -> Answer<'_, ()> {
        Box::pin(async move {
            let id = number(&item).ok_or_else(|| missing("item", &item))?;
            #[allow(clippy::cast_possible_truncation, reason = "the module host holds it to a billion seconds")]
            let position = position.map(|p| (p * 1000.0) as i64);
            self.library.set_watched(person, id, position, done).await.map_err(of("item", &item))
        })
    }

    fn change_item(&self, id: String, change: ItemPatch) -> Answer<'_, ()> {
        Box::pin(async move {
            let n = number(&id).ok_or_else(|| missing("item", &id))?;
            let kind = change.kind.map(|k| wms_modules::kind_word(k).to_owned());
            let rating = change.rating.map(|r| (r.system, r.value));
            let edit = Edit { title: change.title, year: change.year, fields: change.fields, kind, rating };
            let rekinded = self.library.edit_for_module(n, edit).await.map_err(|e| match e {
                wms_library::Error::Conflict(_) => {
                    let why = format!("the kind of {id:?} was set by hand, and stays");
                    ModuleProblem::new(409, "WM4065", "An administrator chose the kind", why).fix("Leave it as it is.")
                }
                wms_library::Error::Fixed(_) => {
                    let why = format!("the rating of {id:?} was chosen by hand, and stays");
                    ModuleProblem::new(409, "WM4069", "An administrator chose the rating", why)
                        .fix("Leave it as it is.")
                }
                e => of("item", &id)(e),
            })?;
            if let (Some(library), Some(again)) = (rekinded, self.again.get()) {
                again(library, n);
            }
            Ok(())
        })
    }

    fn set_play_route(&self, id: String, route: Option<String>, module: String, owns: bool) -> Answer<'_, bool> {
        Box::pin(async move {
            let n = number(&id).ok_or_else(|| missing("item", &id))?;
            self.library.set_module_route(n, route, module, owns).await.map_err(of("item", &id))
        })
    }

    fn delete_item(&self, id: String) -> Answer<'_, ()> {
        Box::pin(async move {
            let n = number(&id).ok_or_else(|| missing("item", &id))?;
            self.library.take_out(n).await.map_err(of("item", &id))
        })
    }

    fn picture(&self, item: String, kind: String) -> Answer<'_, Option<PathBuf>> {
        Box::pin(async move {
            let Some(n) = number(&item) else { return Ok(None) };
            let mut found = self.library.picture_at(n, kind.clone()).await.map_err(unread)?;
            if found.is_none() && kind == "poster" {
                // An album's poster is its cover.
                found = self.library.picture_at(n, "cover".into()).await.map_err(unread)?;
            }
            Ok(found.map(PathBuf::from).filter(|p| p.is_absolute()))
        })
    }

    fn set_picture(
        &self,
        item: String,
        kind: String,
        picture: Option<(&'static str, axum::body::Bytes)>,
    ) -> Answer<'_, bool> {
        Box::pin(async move {
            let n = number(&item).ok_or_else(|| missing("item", &item))?;
            let location = match picture {
                None => None,
                Some((extension, bytes)) => {
                    // The same picture again, as a scan gives it, changes nothing.
                    let has = self.library.module_picture_at(n, kind.clone()).await.map_err(unread)?;
                    if let Some(has) = has
                        && tokio::fs::metadata(&has).await.is_ok_and(|m| m.len() == bytes.len() as u64)
                        && tokio::fs::read(&has).await.is_ok_and(|b| b == bytes)
                    {
                        return Ok(true);
                    }
                    // A name of its own, so nobody is shown an old picture under a new one's address.
                    let (at, turn) = (Timestamp::now().as_microsecond(), self.made.fetch_add(1, Ordering::Relaxed));
                    let path = self.pictures.join(format!("{n}-{kind}-{at}-{turn}.{extension}"));
                    let write = async {
                        tokio::fs::create_dir_all(&self.pictures).await?;
                        tokio::fs::write(&path, &bytes).await
                    };
                    write.await.map_err(|error| {
                        tracing::error!(path = %path.display(), %error, "a module's picture couldn't be kept");
                        ModuleProblem::new(
                            500,
                            "WM3004",
                            "The server couldn't do that. Try again, or check Settings, Logs.",
                            "the picture couldn't be kept",
                        )
                    })?;
                    Some(path.to_string_lossy().into_owned())
                }
            };
            let set = self.library.set_module_picture(n, kind, location.clone()).await;
            if set.is_err() {
                self.forget(location.into_iter().collect()).await;
            }
            let before = set.map_err(|e| match e {
                wms_library::Error::Fixed(why) => {
                    ModuleProblem::new(409, "WM4025", "An administrator's picture stays", why).fix("Leave it as it is.")
                }
                other => of("item", &item)(other),
            })?;
            let had = before.is_some();
            self.forget(before.into_iter().collect()).await;
            Ok(had)
        })
    }

    fn create_library(&self, name: String, kind: String, folder: Option<String>) -> Answer<'_, Library> {
        Box::pin(async move {
            let kind = LibraryKind::from_word(&kind)
                .ok_or_else(|| ModuleProblem::mismatch(format!("this server has no libraries of the kind {kind}")))?;
            let draft = LibraryDraft { name, kind, folders: folder.into_iter().collect() };
            Ok(told_library(self.core.create_module_library(draft).await.map_err(problem)?, &BTreeMap::new()))
        })
    }

    fn empty_library(
        &self,
        name: String,
        kind: String,
        folder: Option<String>,
        held: Vec<i64>,
    ) -> Answer<'_, Option<Library>> {
        Box::pin(async move {
            let same = name.to_lowercase();
            for l in self.core.libraries_for_server().await.map_err(problem)? {
                let matches = l.kind.word() == kind && l.name.to_lowercase() == same;
                if !matches
                    || !l.folders.is_empty()
                    || held.contains(&l.id)
                    || !self.library.holds_nothing(l.id).await.map_err(unread)?
                {
                    continue;
                }
                let taken = match folder {
                    Some(folder) => {
                        let draft = LibraryDraft { name: l.name, kind: l.kind, folders: vec![folder] };
                        self.core.update_library(l.id, draft).await.map_err(problem)?
                    }
                    None => {
                        self.core.library_changed(l.id);
                        l
                    }
                };
                return Ok(Some(told_library(taken, &BTreeMap::new())));
            }
            Ok(None)
        })
    }

    fn place(&self, library: i64) -> Answer<'_, Option<LibraryPlace>> {
        Box::pin(async move {
            let found = match self.core.library_for_server(library).await {
                Ok(l) => l,
                Err(wms_core::Error::NotFound) => return Ok(None),
                Err(e) => return Err(problem(e)),
            };
            let read_only = self.library.switches(library).await.map_err(unread)?.read_only;
            Ok(Some(LibraryPlace { folders: found.folders, read_only }))
        })
    }

    fn item_at(&self, file: PathBuf) -> Answer<'_, Option<String>> {
        Box::pin(async move {
            let found = self.library.item_at(file.to_string_lossy().into_owned()).await.map_err(unread)?;
            Ok(found.map(|id| id.to_string()))
        })
    }

    fn rate_file(&self, file: PathBuf, rating: Option<RatingValue>) -> Answer<'_, ()> {
        Box::pin(async move {
            let rating = rating.map(|r| (r.system, r.value));
            self.library.rate_file(file.to_string_lossy().into_owned(), rating).await.map_err(unread)
        })
    }

    fn take_out_at(&self, file: PathBuf) -> Answer<'_, ()> {
        Box::pin(async move {
            let path = file.to_string_lossy().into_owned();
            self.library.file_deleted(path.clone()).await.map_err(of("file", &path))
        })
    }

    fn location(&self, item: String) -> Answer<'_, Option<PathBuf>> {
        Box::pin(async move {
            let Some(n) = number(&item) else { return Ok(None) };
            let found = self.library.item_path(n).await.map_err(unread)?;
            Ok(found.map(PathBuf::from).filter(|p| p.is_absolute()))
        })
    }

    fn beside_put(
        &self,
        module: String,
        patterns: Vec<String>,
        item: String,
        name: String,
        data: Vec<u8>,
    ) -> Answer<'_, ()> {
        Box::pin(async move {
            let n = number(&item).ok_or_else(|| missing("item", &item))?;
            let patterns = BesidePatterns::new(&patterns).map_err(|_| unlisted())?;
            self.library.beside_put(&module, &patterns, n, &name, data).await.map_err(beside(false))
        })
    }

    fn beside_get(&self, module: String, patterns: Vec<String>, item: String, name: String) -> Answer<'_, Vec<u8>> {
        Box::pin(async move {
            let n = number(&item).ok_or_else(|| missing("item", &item))?;
            let patterns = BesidePatterns::new(&patterns).map_err(|_| missing("file", &name))?;
            self.library.beside_get(&module, &patterns, n, &name).await.map_err(beside(true))
        })
    }

    fn beside_delete(&self, module: String, patterns: Vec<String>, item: String, name: String) -> Answer<'_, ()> {
        Box::pin(async move {
            let n = number(&item).ok_or_else(|| missing("item", &item))?;
            let patterns = BesidePatterns::new(&patterns).map_err(|_| unlisted())?;
            self.library.beside_delete(&module, &patterns, n, &name).await.map_err(beside(false))
        })
    }

    fn rename_library(&self, id: String, name: String) -> Answer<'_, Library> {
        Box::pin(async move {
            let n = number(&id).ok_or_else(|| missing("library", &id))?;
            let now = self.core.library_for_server(n).await.map_err(problem)?;
            let draft = LibraryDraft { name, kind: now.kind, folders: now.folders };
            let now = self.core.update_library(n, draft).await.map_err(problem)?;
            Ok(told_library(now, &item_counts(&self.db).await?))
        })
    }

    fn delete_library(&self, id: String) -> Answer<'_, ()> {
        Box::pin(async move {
            let n = number(&id).ok_or_else(|| missing("library", &id))?;
            let pictures = self.library.module_pictures(n).await.map_err(unread)?;
            // Its items first, so they leave the search index too.
            self.library.empty(n).await.map_err(of("library", &id))?;
            self.core.delete_library(n).await.map_err(problem)?;
            self.forget(pictures).await;
            Ok(())
        })
    }

    fn put_items(&self, module: String, library: String, entries: Vec<LibraryEntry>) -> Answer<'_, Vec<String>> {
        Box::pin(async move {
            let n = number(&library).ok_or_else(|| missing("library", &library))?;
            let one = |e: LibraryEntry| Entry {
                path: e.path,
                kind: e.kind,
                module_kind: e.module_kind,
                title: e.title,
                tags: e.tags,
                fields: e.fields,
                rating: e.rating.map(|r| (r.system, r.value)),
                // The module host has checked it, and made it the whole path.
                file: e.file.map(PathBuf::from),
            };
            let before = self.library.module_pictures(n).await.map_err(unread)?;
            let entries = entries.into_iter().map(one).collect();
            let ids = self.library.put_entries(n, &module, entries).await.map_err(of("library", &library))?;
            if !before.is_empty() {
                // Those of the items that went.
                let kept: HashSet<String> =
                    self.library.module_pictures(n).await.map_err(unread)?.into_iter().collect();
                self.forget(before.into_iter().filter(|p| !kept.contains(p)).collect()).await;
            }
            Ok(ids.iter().map(i64::to_string).collect())
        })
    }
}

/// The server's scans, for modules.
pub struct Scans(pub wms_library::Scanner);

/// The modules, as the backups tell them that one is about to be made.
pub struct Backups(pub wms_modules::Modules);

impl wms_backup::ModulesTold for Backups {
    fn before_backup(&self) -> std::pin::Pin<Box<dyn Future<Output = Vec<wms_backup::ModuleFiles>> + Send + '_>> {
        Box::pin(async move {
            let told = self.0.before_backup().await;
            told.into_iter().map(|p| wms_backup::ModuleFiles { module: p.module, also: p.also }).collect()
        })
    }

    fn after_backup(&self, worked: bool) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(self.0.after_backup(worked))
    }

    fn before_restore(&self) -> std::pin::Pin<Box<dyn Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(self.0.before_restore())
    }
}

impl wms_modules::Scans for Scans {
    fn start(&self, library: i64, asker: ScanAsker) -> Answer<'_, i64> {
        use wms_library::{ScanMode, Started};
        Box::pin(async move {
            let id = library.to_string();
            let asked = self.0.start_for_module(library, ScanMode::Changes, asker.name, asker.person).await;
            match asked.map_err(of("library", &id))? {
                (Started::Started | Started::AlreadyRunning, Some(task)) => Ok(task),
                (Started::ModuleOff { name, .. }, _) => Err(ModuleProblem::new(
                    503,
                    "WM5004",
                    "The module is off",
                    format!("{name} scans this library, and it is turned off"),
                )),
                (Started::NothingToScan, _) => {
                    Err(ModuleProblem::mismatch("this kind of library has nothing in folders to scan"))
                }
                // Another scan of it is starting or ending this moment.
                _ => Err(ModuleProblem::new(409, "WM4002", "It's there already", "the library is being scanned")
                    .fix("Ask again in a little while.")),
            }
        })
    }

    fn now(&self, library: i64) -> LibraryScan {
        let now = self.0.snapshot(library);
        let count = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
        LibraryScan {
            running: now.running,
            scan: now.scan,
            done: count(now.done),
            found: count(now.found),
            total: now.total.map(count),
            started_at: now.started_at.and_then(time),
        }
    }

    fn cancel(&self, library: i64) -> bool {
        self.0.cancel(library)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_disc_folder_is_told_by_what_is_in_it_and_a_file_by_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let disc = dir.path().join("Sample disc");
        std::fs::create_dir_all(disc.join("BDMV/STREAM")).unwrap();
        std::fs::write(disc.join("BDMV/STREAM/00001.m2ts"), b"12345").unwrap();
        std::fs::write(disc.join("BDMV/index.bdmv"), b"1").unwrap();
        let (told, places, source) = files(vec![(disc.to_string_lossy().into_owned(), 0, 0)]);
        let paths: Vec<_> = told.iter().map(|f| (f.index, f.path.as_str(), f.size)).collect();
        assert_eq!(paths, [(0, "BDMV/STREAM/00001.m2ts", 5), (1, "BDMV/index.bdmv", 1)]);
        assert_eq!(places[0].path, disc.join("BDMV/STREAM/00001.m2ts"));
        assert_eq!(source, Some(ItemDetailSource::DiscFolder));

        let (told, _, source) = files(vec![("/srv/films/Sample.mkv".into(), 9, 2_500_000_000)]);
        assert_eq!((told[0].path.as_str(), told[0].name.as_str(), told[0].size), ("Sample.mkv", "Sample.mkv", 9));
        assert_eq!(source, Some(ItemDetailSource::File));
        assert_eq!(told[0].modified, Timestamp::from_millisecond(2500).ok(), "from what the scan kept");
        let folders = ["/srv/photos", "/srv/photos/2019"].map(PathBuf::from);
        let folder = |file: &str| folder_in(&folders, Path::new(file));
        assert_eq!(folder("/srv/photos/2018/Summer/a.jpg").as_deref(), Some("2018/Summer"));
        assert_eq!(folder("/srv/photos/2019/a.jpg").as_deref(), Some(""), "the nearest of its library's folders");
        assert_eq!(folder("/srv/other/a.jpg"), None, "never a folder outside the library");
        assert_eq!(moment("2024-05-06T07:08:09-03:30"), "2024-05-06T10:38:09Z".parse().ok());
        assert!(moment("2024-05-06T07:08:09").is_some() && moment("yesterday").is_none());
        assert_eq!(files(vec![("/srv/discs/Sample.ISO".into(), 9, 0)]).2, Some(ItemDetailSource::DiscImage));
        let several = ["/srv/g/one/a.cue", "/srv/g/one/a.bin", "/srv/g/two/a.cue"].map(|p| (p.to_owned(), 1, 0));
        let told = files(several.into()).0;
        let paths: Vec<_> = told.iter().map(|f| (f.name.as_str(), f.path.as_str())).collect();
        assert_eq!(paths, [("a.cue", "one/a.cue"), ("a.bin", "one/a.bin"), ("a.cue", "two/a.cue")], "in their order");
        assert!(may_be_folder(Path::new("/srv/A film (2001) vol. 2")) && !may_be_folder(Path::new("/srv/a.mkv")));
    }
}
