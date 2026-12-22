// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The people in an NFO file and in a video's own tags (LIB-122, the NFO and tag half). Reads the layouts Kodi, Emby
//! and others write:
//!
//! ```text
//! <actor><name/><role/><order/><thumb/><tmdbid/><imdbid/><type>GuestStar</type></actor>
//! <director>A / B</director> <credits>Writer</credits> <writer/> <producer/> <composer/> ...
//! ```
//!
//! Kodi writes one `<role>` per part played, numbers its actors with `<order>` (others with `<sortorder>`), and
//! joins several names in one tag with " / ". Other servers write most of the crew as `<actor>` with a `<type>` that
//! says what they did. An episode's actors are its guest stars; the series regulars among them are told apart when
//! credits are read, from the show's cast.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use super::clean;
use super::xml::Element;

/// What a credit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// In the regular cast: a film's, or a show's series regulars.
    Cast,
    /// A guest star in one episode.
    Guest,
    /// Behind the camera, in a department.
    Crew,
}

/// Where credits come from, best first: an NFO is a file beside the media (the owner's, or one this server wrote,
/// which holds what an online source said); tags are a file's own tags, which name few.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CreditSource {
    /// A file beside the media.
    Nfo,
    /// TMDB.
    Tmdb,
    /// TheTVDB.
    Tvdb,
    /// TVmaze.
    Tvmaze,
    /// A file's own tags.
    Tags,
}

/// A person's numbers at the online sources.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonIds {
    /// TMDB.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tmdb: String,
    /// IMDb.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub imdb: String,
    /// TheTVDB.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tvdb: String,
    /// TVmaze.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tvmaze: String,
}

/// One credit as a source gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreditIn {
    /// The person's name.
    pub name: String,
    /// Their numbers at the online sources.
    pub ids: PersonIds,
    /// A web address, or a picture beside the media (a whole path).
    pub photo: String,
    /// Cast, guest or crew.
    pub role: Role,
    /// Crew: a key from [`DEPARTMENTS`], or a source's own name for one.
    pub department: String,
    /// Crew: Director, Screenplay, Set Decoration ...
    pub job: String,
    /// Cast and guests: who they played.
    pub character: String,
    /// Cast: billing order, 0 first.
    pub order: i32,
}

impl CreditIn {
    fn new(name: &str, role: Role) -> CreditIn {
        CreditIn {
            name: name.into(),
            ids: PersonIds::default(),
            photo: String::new(),
            role,
            department: String::new(),
            job: String::new(),
            character: String::new(),
            order: 0,
        }
    }
}

/// Crew departments in the order a page lists them: the key the API sends and the name a page shows. The names are
/// TMDB's, which Kodi, other media servers and TVDB's own people types map onto.
pub const DEPARTMENTS: &[(&str, &str)] = &[
    ("directing", "Directing"),
    ("writing", "Writing"),
    ("production", "Production"),
    ("camera", "Camera"),
    ("lighting", "Lighting"),
    ("editing", "Editing"),
    ("sound", "Sound"),
    ("art", "Art"),
    ("costume", "Costume & Make-Up"),
    ("effects", "Visual Effects"),
    ("crew", "Crew"),
];

fn department_label(key: &str) -> &'static str {
    DEPARTMENTS.iter().find(|d| d.0 == key).map_or("Crew", |d| d.1)
}

/// Words in a job that place it in a department when the source names none.
const JOB_DEPARTMENTS: &[(&str, &[&str])] = &[
    (
        "art",
        &[
            "production design",
            "art direct",
            "set decor",
            "set design",
            "art department",
            "props",
            "property master",
            "construction",
        ],
    ),
    ("costume", &["costume", "make-up", "makeup", "hair", "wardrobe"]),
    ("effects", &["visual effect", "vfx", "special effect", "animation"]),
    ("camera", &["photography", "cinematograph", "camera", "steadicam"]),
    ("lighting", &["gaffer", "lighting", "electrician"]),
    ("editing", &["editor", "editing", "colorist", "colourist"]),
    ("sound", &["composer", "music", "sound", "foley", "mixer"]),
    ("writing", &["writer", "screenplay", "story", "novel", "teleplay", "author", "creator"]),
    ("directing", &["director", "directed"]),
    ("production", &["producer", "casting", "production manager", "line producer"]),
];

/// Turns a department as a source writes it ("Directing", "Costume & Make-Up", "Visual Effects") or a job with no
/// department ("Director", "Set Decoration") into a key.
pub fn department_of(department: &str, job: &str) -> &'static str {
    let d = department.trim().to_lowercase();
    let starts = |p: &str| d.starts_with(p);
    match () {
        _ if d.is_empty() => {}
        _ if starts("direct") => return "directing",
        _ if starts("writ") => return "writing",
        _ if starts("produc") => return "production",
        _ if starts("camera") || starts("photograph") => return "camera",
        _ if starts("light") => return "lighting",
        _ if starts("edit") => return "editing",
        _ if starts("sound") || starts("music") => return "sound",
        _ if starts("art") => return "art",
        _ if starts("costume") || d.contains("make") => return "costume",
        _ if d.contains("effect") || d == "vfx" => return "effects",
        _ if d == "crew" => return "crew",
        _ => {}
    }
    let j = job.to_lowercase();
    for (dept, words) in JOB_DEPARTMENTS {
        if words.iter().any(|w| j.contains(w)) {
            return dept;
        }
    }
    "crew"
}

/// Orders the jobs of a department: the ones a page names first come first.
pub fn rank_job(job: &str) -> u32 {
    match job.to_lowercase().as_str() {
        "director"
        | "screenplay"
        | "producer"
        | "director of photography"
        | "cinematography"
        | "editor"
        | "original music composer"
        | "production design"
        | "production designer"
        | "costume design"
        | "costume designer"
        | "visual effects supervisor" => 0,
        "co-director" | "writer" | "executive producer" | "music" | "composer" | "art direction" | "art director"
        | "makeup artist" => 1,
        "series director" | "teleplay" | "co-producer" | "sound designer" | "set decoration" | "set decorator"
        | "hairstylist" => 2,
        "story" | "casting" => 3,
        "novel" => 4,
        "characters" => 5,
        "creator" => 6,
        "author" => 7,
        _ => 50,
    }
}

/// How two spellings of a name are told to be the same person: case, accents, punctuation and spacing don't count.
pub fn person_key(name: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in name.to_lowercase().nfkd() {
        if unicode_normalization::char::is_combining_mark(c) {
            continue;
        }
        if c.is_alphanumeric() {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.push(c);
        } else {
            space = true;
        }
    }
    out
}

/// Splits a field that holds several names, as Kodi writes them ("A / B") and tags and other servers do ("A, B",
/// "A; B").
pub fn split_names(s: &str) -> Vec<String> {
    s.split(['/', ',', ';', '|']).map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned).collect()
}

/// Turns names a source writes in one field into credits of one job.
pub fn credits_from_text(text: &str, role: Role, dept: &str, job: &str) -> Vec<CreditIn> {
    split_names(text)
        .into_iter()
        .map(|n| {
            let mut c = CreditIn::new(&n, role);
            c.department = dept.into();
            c.job = job.into();
            c
        })
        .collect()
}

/// Gives each of a source's cast its billing order: the source's own when it gives one, else the order it lists them in.
pub fn cast_order(list: &mut [CreditIn], given: &[i32]) {
    let any = given.iter().any(|&o| o > 0);
    for (i, c) in list.iter_mut().enumerate() {
        c.order = match given.get(i) {
            Some(&o) if any => o,
            _ => i as i32,
        };
    }
}

const MAX_PERSON_NAME: usize = 160;
const MAX_CHARACTER: usize = 200;
const MAX_JOB: usize = 100;

fn is_remote(s: &str) -> bool {
    let l = s.to_ascii_lowercase();
    l.starts_with("http://") || l.starts_with("https://")
}

/// Checks and trims one credit before it is kept; false for one that names nobody or has no role this knows.
pub fn clean_credit(mut c: CreditIn) -> Option<CreditIn> {
    c.name = clean::line(&c.name, MAX_PERSON_NAME);
    if person_key(&c.name).is_empty() {
        return None;
    }
    match c.role {
        Role::Cast | Role::Guest => {
            c.department.clear();
            c.job.clear();
            c.character = clean::line(&c.character, MAX_CHARACTER);
        }
        Role::Crew => {
            c.job = clean::line(&c.job, MAX_JOB);
            c.department = department_of(&c.department, &c.job).to_owned();
            c.character.clear();
            if c.job.is_empty() {
                c.job = department_label(&c.department).to_owned();
            }
        }
    }
    c.photo = clean::line(&c.photo, 1000);
    let b = c.photo.as_bytes();
    let whole_path = c.photo.starts_with('/') || (b.len() > 2 && b[1] == b':');
    if !c.photo.is_empty() && !is_remote(&c.photo) && !whole_path {
        c.photo.clear(); // a picture is a web address or a whole path, never something relative
    }
    for id in [&mut c.ids.tmdb, &mut c.ids.imdb, &mut c.ids.tvdb, &mut c.ids.tvmaze] {
        *id = clean::clip_chars(id.trim(), 20);
    }
    c.order = c.order.max(0);
    Some(c)
}

// ---------------------------------------------------------------- reading an NFO

/// An `<actor>`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NfoActor {
    /// `<name>`.
    pub name: String,
    /// One `<role>` per part played.
    pub roles: Vec<String>,
    /// `<order>`.
    pub order: String,
    /// `<sortorder>`.
    pub sort_order: String,
    /// `<thumb>`.
    pub thumb: String,
    /// `<type>`: Actor, GuestStar, or a crew job some servers write this way.
    pub kind: String,
    /// `<tmdbid>`.
    pub tmdb_id: String,
    /// `<imdbid>`.
    pub imdb_id: String,
    /// `<tvdbid>`.
    pub tvdb_id: String,
    /// `<uniqueid type="...">`.
    pub unique_ids: Vec<(String, String)>,
}

/// A crew tag: the name as its text (Kodi), or in a `<name>` inside it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NfoCrewTag {
    /// The text of the tag.
    pub text: String,
    /// `<name>` inside it.
    pub name: String,
    /// Its `tmdbid` attribute.
    pub tmdb_id: String,
    /// Its `imdbid` attribute.
    pub imdb_id: String,
}

/// The crew tags read, in the order they are read, with the job each means.
const CREW_TAGS: &[(&str, &str)] = &[
    ("director", "Director"),
    ("credits", "Writer"),
    ("writer", "Writer"),
    ("producer", "Producer"),
    ("composer", "Composer"),
    ("cinematographer", "Director of Photography"),
    ("editor", "Editor"),
    ("productiondesigner", "Production Design"),
    ("artdirector", "Art Direction"),
    ("setdecorator", "Set Decoration"),
    ("costumedesigner", "Costume Design"),
];

/// What one NFO may name, before the credits' own limit.
pub const MAX_NFO_PEOPLE: usize = 1000;

/// The part of a movie, tvshow or episodedetails NFO that names people.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NfoPeople {
    /// Every `<actor>`.
    pub actors: Vec<NfoActor>,
    /// Crew tags by tag name.
    pub crew: Vec<(String, Vec<NfoCrewTag>)>,
}

impl NfoPeople {
    /// Reads the people of a root element.
    pub fn from_element(root: &Element) -> NfoPeople {
        let mut p = NfoPeople::default();
        for a in root.all("actor").take(MAX_NFO_PEOPLE) {
            p.actors.push(NfoActor {
                name: a.child_text("name").to_owned(),
                roles: a.texts("role"),
                order: a.child_text("order").to_owned(),
                sort_order: a.child_text("sortorder").to_owned(),
                thumb: a.child_text("thumb").to_owned(),
                kind: a.child_text("type").to_owned(),
                tmdb_id: a.child_text("tmdbid").to_owned(),
                imdb_id: a.child_text("imdbid").to_owned(),
                tvdb_id: a.child_text("tvdbid").to_owned(),
                unique_ids: a
                    .all("uniqueid")
                    .map(|u| (u.attr("type").unwrap_or("").to_owned(), u.text.clone()))
                    .collect(),
            });
        }
        for (tag, _) in CREW_TAGS {
            let tags: Vec<NfoCrewTag> = root
                .all(tag)
                .take(MAX_NFO_PEOPLE)
                .map(|t| NfoCrewTag {
                    text: t.text.clone(),
                    name: t.child_text("name").to_owned(),
                    tmdb_id: t.attr("tmdbid").unwrap_or("").to_owned(),
                    imdb_id: t.attr("imdbid").unwrap_or("").to_owned(),
                })
                .collect();
            p.crew.push(((*tag).to_owned(), tags));
        }
        p
    }

    /// Turns an NFO's people into credits. `episode`: its actors are guest stars. `photos` finds a picture in an
    /// `.actors` folder, which is used before the NFO's `<thumb>`.
    pub fn credits(&self, episode: bool, photos: Option<&ActorPhotos>) -> Vec<CreditIn> {
        let find = |name: &str| photos.map(|p| p.find(name)).unwrap_or_default();
        let mut out: Vec<CreditIn> = Vec::new();
        for (i, a) in self.actors.iter().enumerate() {
            if out.len() >= MAX_NFO_PEOPLE {
                break;
            }
            let name = a.name.trim();
            if name.is_empty() {
                continue;
            }
            let mut ids = PersonIds {
                tmdb: a.tmdb_id.trim().into(),
                imdb: a.imdb_id.trim().into(),
                tvdb: a.tvdb_id.trim().into(),
                tvmaze: String::new(),
            };
            for (t, v) in &a.unique_ids {
                let v = v.trim().to_owned();
                match t.trim().to_lowercase().as_str() {
                    "tmdb" => ids.tmdb = v,
                    "imdb" => ids.imdb = v,
                    "tvdb" => ids.tvdb = v,
                    "tvmaze" => ids.tvmaze = v,
                    _ => {}
                }
            }
            // The owner's own picture beside the media comes before one on the web.
            let mut photo = find(name);
            if photo.is_empty() {
                photo = clean::url(&a.thumb).unwrap_or_default();
            }
            let order = [&a.order, &a.sort_order]
                .iter()
                .find_map(|o| o.trim().parse::<i32>().ok().filter(|n| *n >= 0))
                .unwrap_or(i as i32);
            let (role, job) = actor_role(&a.kind, episode);
            if role == Role::Crew {
                let mut c = CreditIn::new(name, Role::Crew);
                c.ids = ids;
                c.photo = photo;
                c.job = job;
                c.order = order;
                out.push(c);
                continue;
            }
            let roles: Vec<&str> =
                if a.roles.is_empty() { vec![""] } else { a.roles.iter().map(String::as_str).collect() };
            for r in roles {
                let mut c = CreditIn::new(name, role);
                c.ids = ids.clone();
                c.photo = photo.clone();
                c.character = r.trim().into();
                c.order = order;
                out.push(c);
            }
        }
        for (tag, job) in CREW_TAGS {
            let Some((_, tags)) = self.crew.iter().find(|(t, _)| t == tag) else { continue };
            for t in tags {
                let text = if t.name.trim().is_empty() { t.text.trim() } else { t.name.trim() };
                for name in split_names(text) {
                    if out.len() >= MAX_NFO_PEOPLE {
                        return out;
                    }
                    let (name, job) = match job_in_parens(&name) {
                        Some((n, j)) => (n, j),
                        None => (name, (*job).to_owned()),
                    };
                    let mut c = CreditIn::new(&name, Role::Crew);
                    c.ids = PersonIds {
                        tmdb: t.tmdb_id.trim().into(),
                        imdb: t.imdb_id.trim().into(),
                        ..PersonIds::default()
                    };
                    c.photo = find(&name);
                    c.job = job;
                    out.push(c);
                }
            }
        }
        out
    }
}

/// A name with what they did after it: "Ana Lima (Screenplay)".
fn job_in_parens(name: &str) -> Option<(String, String)> {
    let name = name.trim();
    let inner_end = name.strip_suffix(')')?;
    let open = inner_end.rfind('(')?;
    let job = inner_end[open + 1..].trim();
    let who = inner_end[..open].trim();
    if who.is_empty()
        || job.is_empty()
        || job.contains(['(', ')'])
        || who.contains(['(', ')']) && who.matches('(').count() != who.matches(')').count()
    {
        return None;
    }
    Some((who.to_owned(), job.to_owned()))
}

/// What an `<actor>` with this `<type>` did: some servers name the crew this way too.
pub fn actor_role(kind: &str, episode: bool) -> (Role, String) {
    let t: String = kind.split_whitespace().collect::<String>().to_lowercase();
    match t.as_str() {
        "" | "actor" | "voice" | "voiceactor" => (if episode { Role::Guest } else { Role::Cast }, String::new()),
        "gueststar" | "guest" => (Role::Guest, String::new()),
        _ => (Role::Crew, kind.trim().to_owned()), // Director, Writer, Producer, Composer, Conductor, Lyricist, Editor ...
    }
}

/// Finds actors' pictures in an `.actors` folder, as Kodi keeps them (`.actors/Ana_Lima.jpg`). The folder is read
/// once, and only plain files in it count.
#[derive(Debug, Clone, Default)]
pub struct ActorPhotos {
    files: HashMap<String, String>,
}

/// Bounds how many pictures of one folder are kept in mind.
pub const MAX_ACTOR_PHOTOS: usize = 5000;

impl ActorPhotos {
    /// Reads the `.actors` folders under these directories (which must be whole paths).
    pub fn read(dirs: &[&Path]) -> ActorPhotos {
        let mut files = HashMap::new();
        for dir in dirs {
            if !dir.is_absolute() {
                continue; // a picture is a whole path in a library, never a relative one
            }
            let folder = dir.join(".actors");
            let Ok(entries) = std::fs::read_dir(&folder) else { continue };
            for e in entries.flatten() {
                if files.len() >= MAX_ACTOR_PHOTOS {
                    break;
                }
                let name = e.file_name().to_string_lossy().into_owned();
                let ext = name.rsplit_once('.').map(|(_, x)| x.to_ascii_lowercase()).unwrap_or_default();
                if !e.file_type().is_ok_and(|t| t.is_file()) || !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp")
                {
                    continue;
                }
                let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s).to_lowercase();
                files.entry(stem).or_insert_with(|| e.path().to_string_lossy().into_owned());
            }
        }
        ActorPhotos { files }
    }

    /// The picture for a name, or "".
    pub fn find(&self, name: &str) -> String {
        if name.is_empty() {
            return String::new();
        }
        self.files.get(&name.trim().replace(' ', "_").to_lowercase()).cloned().unwrap_or_default()
    }

    /// Gives people without a picture one from the folder.
    pub fn fill(&self, list: &mut [CreditIn]) {
        for c in list {
            if c.photo.is_empty() {
                c.photo = self.find(&c.name);
            }
        }
    }
}

// ---------------------------------------------------------------- file tags

/// The tags a video's container may name people in (Matroska's names, which ffprobe passes on as they are written,
/// and what MP4's ©dir becomes), with what each says they did. A file's "artist" is who made the music, or nobody in
/// particular, never its director.
fn tag_job(key: &str) -> Option<(Role, &'static str)> {
    Some(match key {
        "director" | "©dir" | "directed_by" => (Role::Crew, "Director"),
        "written_by" | "writer" => (Role::Crew, "Writer"),
        "screenplay_by" => (Role::Crew, "Screenplay"),
        "producer" => (Role::Crew, "Producer"),
        "executive_producer" => (Role::Crew, "Executive Producer"),
        "coproducer" => (Role::Crew, "Co-Producer"),
        "composer" => (Role::Crew, "Composer"),
        "director_of_photography" => (Role::Crew, "Director of Photography"),
        "edited_by" => (Role::Crew, "Editor"),
        "production_designer" => (Role::Crew, "Production Design"),
        "costume_designer" => (Role::Crew, "Costume Design"),
        "actor" => (Role::Cast, ""),
        _ => return None,
    })
}

/// Turns a file's tags into credits, in a fixed order whatever order the tags came in (a map is sorted by key).
pub fn credits_from_tags(tags: &BTreeMap<String, String>) -> Vec<CreditIn> {
    let mut out = Vec::new();
    for (k, v) in tags {
        let Some((role, job)) = tag_job(k.trim().to_lowercase().as_str()) else { continue };
        let mut list = credits_from_text(v, role, "", job);
        if role == Role::Cast {
            cast_order(&mut list, &[]);
        }
        out.extend(list);
    }
    // Cast first, then crew in the order of the tag names.
    out.sort_by_key(|c| match c.role {
        Role::Cast => 0,
        Role::Guest => 1,
        Role::Crew => 2,
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sidecars::xml;

    fn people(body: &str) -> NfoPeople {
        NfoPeople::from_element(&xml::parse(format!("<movie>{body}</movie>").as_bytes()).unwrap())
    }

    #[test]
    fn actors_and_crew_of_an_nfo() {
        let p = people(
            "<actor><name>Ana Lima</name><role>Mara</role><role>Mara's twin</role><order>2</order><tmdbid>77</tmdbid></actor>\
             <actor><name>Bo Reed</name><type>Director</type></actor>\
             <director>Cy Ford / Di Gray</director><credits>Ed Hale (Screenplay)</credits><producer><name>Fay Ito</name></producer>",
        );
        let list = p.credits(false, None);
        let mara: Vec<_> = list.iter().filter(|c| c.name == "Ana Lima").collect();
        assert_eq!(mara.len(), 2);
        assert_eq!((mara[0].order, mara[0].ids.tmdb.as_str(), mara[1].character.as_str()), (2, "77", "Mara's twin"));
        assert!(list.iter().any(|c| c.name == "Bo Reed" && c.role == Role::Crew && c.job == "Director"));
        assert!(list.iter().any(|c| c.name == "Di Gray" && c.job == "Director"));
        assert!(list.iter().any(|c| c.name == "Ed Hale" && c.job == "Screenplay"));
        assert!(list.iter().any(|c| c.name == "Fay Ito" && c.job == "Producer"));
    }

    #[test]
    fn an_episodes_actors_are_guests() {
        let p = people("<actor><name>Ana Lima</name></actor><actor><name>Bo Reed</name><type>GuestStar</type></actor>");
        assert!(p.credits(true, None).iter().all(|c| c.role == Role::Guest));
        assert_eq!(p.credits(false, None)[0].role, Role::Cast);
    }

    #[test]
    fn photos_come_from_the_actors_folder_first() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join(".actors")).unwrap();
        std::fs::write(d.path().join(".actors/Ana_Lima.jpg"), b"x").unwrap();
        let photos = ActorPhotos::read(&[d.path()]);
        let p = people(
            "<actor><name>Ana Lima</name><thumb>https://example.org/a.jpg</thumb></actor><actor><name>Bo Reed</name><thumb>https://example.org/b.jpg</thumb></actor><actor><name>Cy</name><thumb>javascript:x</thumb></actor>",
        );
        let list = p.credits(false, Some(&photos));
        assert!(list[0].photo.ends_with("Ana_Lima.jpg"));
        assert_eq!(list[1].photo, "https://example.org/b.jpg");
        assert_eq!(list[2].photo, "");
    }

    #[test]
    fn tags_name_people_in_a_fixed_order() {
        let mut tags = BTreeMap::new();
        tags.insert("DIRECTOR".to_string(), "Cy Ford".to_string());
        tags.insert("artist".to_string(), "Not Credited".to_string());
        tags.insert("actor".to_string(), "Ana Lima, Bo Reed".to_string());
        let list = credits_from_tags(&tags);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].name, "Ana Lima");
        assert_eq!(list[1].order, 1);
        assert_eq!((list[2].job.as_str(), list[2].role), ("Director", Role::Crew));
    }

    #[test]
    fn credits_are_cleaned() {
        let mut c = CreditIn::new("  <b>Ana</b> Lima ", Role::Crew);
        c.job = "Set Decoration".into();
        c.photo = "relative/pic.jpg".into();
        let c = clean_credit(c).unwrap();
        assert_eq!((c.name.as_str(), c.department.as_str(), c.photo.as_str()), ("Ana Lima", "art", ""));
        assert!(clean_credit(CreditIn::new("  ", Role::Cast)).is_none());
        assert_eq!(person_key("Zoë  O'Neil"), "zoe o neil");
        assert_eq!(department_of("Costume & Make-Up", ""), "costume");
        assert_eq!(department_of("", "Gaffer"), "lighting");
    }
}
