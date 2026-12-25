// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the music library's front page has for everybody, with or without a history: tiles to start from, mixes by
//! genre and decade, and albums to come back to. Every query is bounded, so a big library costs a small server about
//! what a small one does, and every one holds to the viewer's limits as the lists do.

use std::collections::{BTreeMap, HashMap, HashSet};

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, params_from_iter, types::Value};

use super::{
    AlbumQuery, AlbumSort, Mix, Plan, QUICK, ROW_ARTISTS, Sql, album_plan, album_seen, artist_pictures, artist_seen,
    down, libraries, list_of, mixes, quick, song_seen, songs, up, your_artists,
};
use crate::categories::capitals;
use crate::{Error, Library};

/// The most albums offered to come back to.
const BACK: usize = 20;
/// How long an album rests before it is offered again, in seconds.
const RESTED: i64 = 90 * 24 * 60 * 60;
/// How many albums are looked at to find those.
const LOOKED_AT: i64 = 1000;
/// The songs looked at for mixes: this many stretches, spread over the library, of this many songs at most.
const STRETCHES: i64 = 40;
/// The songs of one stretch.
const STRETCH: i64 = 100;
/// The fewest songs a genre or a decade has to make a mix.
const MIX_SONGS: usize = 4;
/// The most mixes of genres, and of decades.
const GENRE_MIXES: usize = 6;
/// The most mixes of decades.
const DECADE_MIXES: usize = 4;
/// The artists a mix names.
const NAMED: usize = 3;
/// With this many genres of more than one album, a genre of one album makes no mix.
const FEWEST_GENRES: usize = 3;

/// A mix as the front page shows it: pressing it plays the station of its seed (see [`Library::radio`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontMix {
    /// The song the station starts from.
    pub seed: i64,
    /// Its name: an artist, a genre or a decade.
    pub title: String,
    /// A few of the artists in it.
    pub artists: Vec<String>,
    /// The title whose picture stands for it: the artist, or an album of theirs.
    pub picture: Option<i64>,
}

/// A song as a mix looks at it.
struct Sampled {
    id: i64,
    artist_id: i64,
    artist: String,
    genres: Vec<String>,
    year: Option<i64>,
    album: Option<i64>,
}

/// Songs from all over the library that the viewer may hear and hasn't turned down.
fn sample(c: &Connection, viewer: &Viewer, library: Option<i64>) -> Result<Vec<Sampled>, Error> {
    let scope = libraries(c, viewer, library, "i")?;
    // None of the libraries asked for is the viewer's.
    if !scope.starts_with('+') {
        return Ok(Vec::new());
    }
    // Without the `+` this walks the library's index, which has the first and last song at hand.
    let ends = format!(
        "SELECT min(i.id), max(i.id) FROM items i WHERE i.kind = 'track' AND {}",
        scope.trim_start_matches('+')
    );
    let found: (Option<i64>, Option<i64>) = c.query_row(&ends, [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let (Some(first), Some(last)) = found else { return Ok(Vec::new()) };
    let seen = song_seen(viewer);
    let stretches = if last - first < STRETCHES * STRETCH { 1 } else { STRETCHES };
    let width = (last - first) / stretches + 1;
    let sql = format!(
        "SELECT i.id, g.id, coalesce(nullif(i.album_artist, ''), i.artist), i.genres, coalesce(i.year, p.year), p.id
         FROM items i NOT INDEXED LEFT JOIN items p ON p.id = i.parent_id LEFT JOIN items g ON g.id = p.parent_id
         WHERE i.id >= ? AND i.id < ? AND {} AND {scope}
           AND NOT EXISTS (SELECT 1 FROM item_reactions r WHERE r.account_id = ? AND r.item_id = i.id AND r.value < 0)
         ORDER BY i.id LIMIT ?",
        seen.text
    );
    let mut q = c.prepare(&sql)?;
    let mut all = Vec::new();
    for n in 0..stretches {
        let from = first + n * width;
        let mut args = vec![Value::Integer(from), Value::Integer(from + width)];
        args.extend(seen.args.iter().cloned());
        args.push(Value::Integer(viewer.account.id));
        args.push(Value::Integer(if stretches == 1 { STRETCHES * STRETCH } else { STRETCH }));
        let rows = q.query_map(params_from_iter(&args), |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<i64>>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })?;
        for row in rows {
            let (id, artist_id, artist, genres, year, album) = row?;
            let (Some(artist_id), Some(artist)) = (artist_id, artist) else { continue };
            all.push(Sampled { id, artist_id, artist, genres: list_of(genres), year, album });
        }
    }
    Ok(all)
}

/// The artists of these songs, the one with the most first, with their first song.
fn by_artist<'a>(songs: &[&'a Sampled]) -> Vec<&'a Sampled> {
    let mut found: HashMap<i64, (&Sampled, usize)> = HashMap::new();
    for song in songs {
        found.entry(song.artist_id).or_insert((song, 0)).1 += 1;
    }
    let mut all: Vec<_> = found.into_values().collect();
    all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.id.cmp(&b.0.id)));
    all.into_iter().map(|(song, _)| song).collect()
}

/// What stands between the artists of a joint credit.
const BETWEEN: [&str; 6] = [", ", " & ", "; ", " / ", " feat. ", " ft. "];

/// Up to `most` artists named by these credits, each once. A joint credit is taken apart where one of its artists is
/// known by themselves too; else it stays whole, for a name may well hold a comma.
fn named(credits: &[&str], known: &HashSet<String>, most: usize) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for credit in credits {
        let mut parts = vec![*credit];
        for between in BETWEEN {
            parts = parts.into_iter().flat_map(|p| p.split(between)).map(str::trim).filter(|p| !p.is_empty()).collect();
        }
        if !parts.iter().any(|p| known.contains(&p.to_lowercase())) {
            parts = vec![*credit];
        }
        for part in parts {
            if !all.iter().any(|a| a.to_lowercase() == part.to_lowercase()) {
                all.push(part.to_owned());
            }
        }
    }
    all.truncate(most);
    all
}

/// The artists of these songs by name, as [`named`] compares them.
fn names_of(songs: &[Sampled]) -> HashSet<String> {
    songs.iter().map(|s| s.artist.to_lowercase()).collect()
}

/// The most songs of a mix looked at for a picture of its own.
const FACES: usize = 8;

/// Gives each mix its picture, of its songs given as song and artist with the seed's first: an artist's, or else an
/// album's cover. One no other card of the row has goes first; two cards side by side never share one.
fn with_pictures(
    c: &Connection,
    viewer: &Viewer,
    mut all: Vec<(FrontMix, Vec<(i64, i64)>)>,
) -> Result<Vec<FrontMix>, Error> {
    let artists: Vec<i64> = all.iter().flat_map(|(_, from)| from.iter().map(|(_, artist)| *artist)).collect();
    let faces = artist_pictures(c, viewer, &artists)?;
    let from: Vec<i64> = all.iter().flat_map(|(_, from)| from).map(|(song, _)| *song).collect();
    let covers: HashMap<i64, i64> =
        songs(c, viewer, &from)?.into_iter().filter_map(|s| Some((s.id, s.picture_of?))).collect();
    let mut used = HashSet::new();
    let mut before = None;
    for (mix, from) in &mut all {
        let theirs = || {
            let face = from.iter().filter_map(|(_, artist)| faces.get(artist));
            face.chain(from.iter().filter_map(|(song, _)| covers.get(song))).copied()
        };
        mix.picture = theirs().find(|p| !used.contains(p)).or_else(|| theirs().find(|p| Some(*p) != before));
        used.extend(mix.picture);
        before = mix.picture;
    }
    Ok(all.into_iter().map(|(mix, _)| mix).collect())
}

/// What a genre is called: the spelling with capitals that most songs use, and one written all small (or all large,
/// past an abbreviation's length or when others write it small) gets its capitals.
fn genre_name(spellings: &BTreeMap<&str, usize>) -> Option<String> {
    let small = |n: &str| !n.chars().any(char::is_uppercase);
    let also_small = spellings.keys().any(|n| small(n));
    let shouted = |n: &str| {
        let long = n.chars().count();
        (long > 4 || long == 4 && also_small) && !n.chars().any(char::is_lowercase)
    };
    let (name, _) = spellings.iter().max_by_key(|(name, n)| (!small(name) && !shouted(name), **n))?;
    let name = name.trim();
    Some(if small(name) || shouted(name) { capitals(&name.to_lowercase()) } else { name.to_owned() })
}

/// Mixes by genre, then by decade, from the songs looked at.
fn library_mixes(c: &Connection, viewer: &Viewer, library: Option<i64>) -> Result<Vec<FrontMix>, Error> {
    let sampled = sample(c, viewer, library)?;
    // A genre is told apart as limits do it: capitals don't count. The spelling most songs use names it.
    let mut genres: BTreeMap<String, (BTreeMap<&str, usize>, Vec<&Sampled>)> = BTreeMap::new();
    let mut decades: BTreeMap<i64, Vec<&Sampled>> = BTreeMap::new();
    for song in &sampled {
        let mut own: Vec<String> = Vec::new();
        for genre in song.genres.iter().filter(|g| !g.trim().is_empty()) {
            let key = genre.to_lowercase();
            if own.contains(&key) {
                continue;
            }
            own.push(key.clone());
            let (names, list) = genres.entry(key).or_default();
            *names.entry(genre).or_default() += 1;
            list.push(song);
        }
        if let Some(year) = song.year.filter(|y| (1900..2100).contains(y)) {
            decades.entry(year / 10 * 10).or_default().push(song);
        }
    }
    let mut genres: Vec<(String, Vec<&Sampled>)> = genres
        .into_values()
        .filter(|(_, list)| list.len() >= MIX_SONGS)
        .filter_map(|(names, list)| Some((genre_name(&names)?, list)))
        .collect();
    let one_album = |list: &[&Sampled]| list.iter().all(|s| s.album == list[0].album);
    genres.sort_by_key(|(_, list)| (one_album(list), std::cmp::Reverse(list.len())));
    if genres.iter().filter(|(_, list)| !one_album(list)).count() >= FEWEST_GENRES {
        genres.retain(|(_, list)| !one_album(list));
    }
    genres.truncate(GENRE_MIXES);
    let mut decades: Vec<(String, Vec<&Sampled>)> = decades
        .into_iter()
        .rev()
        .filter(|(_, list)| list.len() >= MIX_SONGS)
        .map(|(decade, list)| (format!("{decade}s"), list))
        .collect();
    decades.sort_by_key(|(_, list)| std::cmp::Reverse(list.len()));
    decades.truncate(DECADE_MIXES);

    let known = names_of(&sampled);
    let mut used: Vec<i64> = Vec::new();
    let mut all = Vec::new();
    for (title, list) in genres.into_iter().chain(decades) {
        let artists = by_artist(&list);
        // A song starts one mix only, so each card has its own.
        let free = |s: &&&Sampled| !used.contains(&s.id);
        let seed = artists.iter().find(free).copied().or_else(|| list.iter().find(|s| !used.contains(&s.id)).copied());
        let Some(seed) = seed else { continue };
        used.push(seed.id);
        let credits: Vec<&str> = artists.iter().take(NAMED * 2).map(|s| s.artist.as_str()).collect();
        let others = artists.iter().filter(|s| s.id != seed.id).map(|s| (s.id, s.artist_id));
        let from = std::iter::once((seed.id, seed.artist_id)).chain(others).take(FACES).collect();
        all.push((FrontMix { seed: seed.id, title, artists: named(&credits, &known, NAMED), picture: None }, from));
    }
    with_pictures(c, viewer, all)
}

/// The mixes of the artists this account plays, each naming others it plays in the same genre.
fn made_for_you(c: &Connection, viewer: &Viewer, library: Option<i64>) -> Result<Vec<FrontMix>, Error> {
    let own: Vec<Mix> = mixes(c, viewer, library)?;
    if own.is_empty() {
        return Ok(Vec::new());
    }
    let sampled = sample(c, viewer, library)?;
    let known = names_of(&sampled);
    let seeds: Vec<i64> = own.iter().map(|m| m.seed).collect();
    let seeds: HashMap<i64, Vec<String>> = songs(c, viewer, &seeds)?.into_iter().map(|s| (s.id, s.genres)).collect();
    let all = own
        .into_iter()
        .map(|mix| {
            let genre = seeds.get(&mix.seed).and_then(|g| g.first()).map(|g| g.to_lowercase());
            let alike: Vec<&Sampled> = sampled
                .iter()
                .filter(|s| s.artist_id != mix.artist_id)
                .filter(|s| genre.as_ref().is_some_and(|g| s.genres.iter().any(|x| x.to_lowercase() == *g)))
                .collect();
            let mut credits = vec![mix.name.as_str()];
            credits.extend(by_artist(&alike).into_iter().take(NAMED * 2).map(|s| s.artist.as_str()));
            let artists = named(&credits, &known, NAMED);
            (FrontMix { seed: mix.seed, title: mix.name, artists, picture: None }, vec![(mix.seed, mix.artist_id)])
        })
        .collect();
    with_pictures(c, viewer, all)
}

/// The artists with the most songs, of those the viewer may hear.
fn most_songs(c: &Connection, viewer: &Viewer, library: Option<i64>, limit: usize) -> Result<Vec<i64>, Error> {
    let albums = libraries(c, viewer, library, "al")?;
    let mut filter = artist_seen(viewer);
    filter.push(libraries(c, viewer, library, "ar")?, []);
    filter.push(super::names_somebody("ar"), []);
    // Counted along the indexes alone; who may be seen is asked of the artists, not of every song.
    let with = Sql {
        text: format!(
            "WITH many (artist, n) AS MATERIALIZED (SELECT al.parent_id, count(*) FROM items al CROSS JOIN items t \
             ON t.parent_id = al.id WHERE al.kind = 'album' AND al.parent_id IS NOT NULL AND {} \
             GROUP BY al.parent_id) ",
            albums.trim_start_matches('+')
        ),
        args: Vec::new(),
    };
    let from = "many CROSS JOIN items ar ON ar.id = many.artist".into();
    let keys = vec![down("many.n"), down("ar.id")];
    Plan { with, from, filter, keys }.ids(c, limit)
}

/// The quick tiles: what was played lately and most, then the newest albums, then the artists with the most songs, up to
/// eight and none twice.
fn tiles(c: &Connection, viewer: &Viewer, library: Option<i64>) -> Result<Vec<i64>, Error> {
    let mut ids = quick(c, viewer, library)?;
    let add = |more: Vec<i64>, ids: &mut Vec<i64>| {
        for id in more {
            if ids.len() < QUICK && !ids.contains(&id) {
                ids.push(id);
            }
        }
    };
    if ids.len() < QUICK {
        let newest = AlbumQuery { library, sort: AlbumSort::Added, ..AlbumQuery::default() };
        if let Some(plan) = album_plan(c, viewer, &newest)? {
            add(plan.ids(c, QUICK)?, &mut ids);
        }
    }
    if ids.len() < QUICK {
        add(most_songs(c, viewer, library, QUICK)?, &mut ids);
    }
    Ok(ids)
}

/// Albums not played for months, or ever, `besides` the ones named: the same ones all day for one person, others the next.
fn rediscover(
    c: &Connection,
    viewer: &Viewer,
    library: Option<i64>,
    besides: &[i64],
    now: i64,
) -> Result<Vec<i64>, Error> {
    let scope = libraries(c, viewer, library, "al")?;
    // A number of the day and the person's own, which puts the albums in an order that holds until tomorrow.
    let turn = (now / (24 * 60 * 60)).wrapping_mul(7919).wrapping_add(viewer.account.id.wrapping_mul(104_729)).abs()
        % 1_000_000_007;
    let key = |of: &str| format!("((({of}.id + {turn}) * 2654435761) % 4294967291)");
    let mut filter = album_seen(viewer);
    filter.push(
        "al.id NOT IN (SELECT t.parent_id FROM progress pr CROSS JOIN items t ON t.id = pr.item_id \
         WHERE pr.account_id = ? AND pr.updated_at > ? AND t.parent_id IS NOT NULL)",
        [Value::Integer(viewer.account.id), Value::Integer(now - RESTED)],
    );
    if !besides.is_empty() {
        let marks = vec!["?"; besides.len()].join(", ");
        filter.push(format!("al.id NOT IN ({marks})"), besides.iter().copied().map(Value::Integer));
    }
    let with = Sql {
        text: format!(
            "WITH some (album) AS MATERIALIZED (SELECT al.id FROM items al WHERE al.kind = 'album' AND {} \
             ORDER BY {} LIMIT {LOOKED_AT}) ",
            scope.trim_start_matches('+'),
            key("al")
        ),
        args: Vec::new(),
    };
    let from = "some CROSS JOIN items al ON al.id = some.album".into();
    let keys = vec![up(key("al")), up("al.id")];
    Plan { with, from, filter, keys }.ids(c, BACK)
}

impl Library {
    /// The titles for the quick tiles of the music front page: albums, and where there are few of those, artists.
    pub async fn music_quick(&self, viewer: &Viewer, library: Option<i64>) -> Result<Vec<i64>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| tiles(c, &viewer, library)).await
    }

    /// Mixes made from what this account plays.
    pub async fn music_made_for_you(&self, viewer: &Viewer, library: Option<i64>) -> Result<Vec<FrontMix>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| made_for_you(c, &viewer, library)).await
    }

    /// Mixes of the library's genres and decades, which need no history.
    pub async fn music_library_mixes(&self, viewer: &Viewer, library: Option<i64>) -> Result<Vec<FrontMix>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| library_mixes(c, &viewer, library)).await
    }

    /// Whether this account has played any artist the viewer may still hear.
    pub async fn music_has_plays(&self, viewer: &Viewer, library: Option<i64>) -> Result<bool, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| Ok(!your_artists(c, &viewer, library)?.is_empty())).await
    }

    /// The artists this account plays, the most played first; with no plays, the artists with the most songs.
    pub async fn music_your_artists(&self, viewer: &Viewer, library: Option<i64>) -> Result<Vec<i64>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let own = your_artists(c, &viewer, library)?;
                if own.is_empty() { most_songs(c, &viewer, library, ROW_ARTISTS as usize) } else { Ok(own) }
            })
            .await
    }

    /// Albums to come back to, `besides` those shown already, in an order that holds for a day at `now` (seconds since 1970).
    pub async fn music_rediscover(
        &self,
        viewer: &Viewer,
        library: Option<i64>,
        besides: Vec<i64>,
        now: i64,
    ) -> Result<Vec<i64>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| rediscover(c, &viewer, library, &besides, now)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mix_names_each_artist_once() {
        let known: HashSet<String> = ["Ada", "Bo", "Cy, the Tall"].map(str::to_lowercase).into();
        assert_eq!(named(&["Ada", "Bo", "Bo, Dee"], &known, 3), ["Ada", "Bo", "Dee"]);
        assert_eq!(named(&["Bo & Dee", "Bo", "Ada"], &known, 3), ["Bo", "Dee", "Ada"]);
        assert_eq!(named(&["Cy, the Tall", "ada", "Ada"], &known, 3), ["Cy, the Tall", "ada"], "a name with a comma");
    }
}
