// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a queue is filled with: a show, a season, an artist or an album stands for what it holds, in its natural order,
//! and a collection for its titles in the collection's order. One query finds it all, with the viewer's limits on every
//! step of the way down, so nothing they may not see comes in, nor anything inside it.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::time::SystemTime;

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, params_from_iter, types::Value};

use super::{MAX_ENTRIES, Place, Queue, State, rank};
use crate::{Error, Library, collections, items};

/// The most rows looked at for one request, what holds titles included.
const MAX_ROWS: i64 = 20_000;

/// How a collection is put in the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectionPlay {
    /// The queue starts over with it.
    Start {
        /// The title of the collection that plays first. None: its first, or any of them when shuffled.
        first: Option<i64>,
        /// In a shuffled order.
        shuffle: bool,
    },
    /// It is added.
    Add(Place),
}

/// A title on the way down from what was asked.
struct Node {
    id: i64,
    kind: String,
    disc: Option<i64>,
    number: Option<i64>,
    year: Option<i64>,
    sort: String,
}

impl Node {
    fn plays(&self) -> bool {
        matches!(self.kind.as_str(), "movie" | "episode" | "video" | "track")
    }

    /// Where it comes beside the others: seasons by number with the specials last, albums by year, songs by disc and
    /// number. What has no number or year comes after what has.
    fn place(&self) -> (bool, i64, i64) {
        let last = i64::MAX;
        match self.kind.as_str() {
            "season" => (false, 0, self.number.filter(|n| *n > 0).unwrap_or(last)),
            "album" => (false, 0, self.year.unwrap_or(last)),
            _ => (true, self.disc.unwrap_or(1), self.number.unwrap_or(last)),
        }
    }

    fn beside(&self, other: &Node) -> Ordering {
        self.place().cmp(&other.place()).then_with(|| self.sort.cmp(&other.sort)).then(self.id.cmp(&other.id))
    }
}

/// Titles to queue for these, and where each one of `wanted` starts among them. What the viewer may not see, or what is
/// missing, is left out. More than a queue holds is an error.
pub(super) fn expand(c: &Connection, viewer: &Viewer, wanted: &[i64]) -> Result<(Vec<i64>, Vec<usize>), Error> {
    held_by(c, viewer, wanted, false)
}

/// The same titles, up to what a queue holds: what comes after that is left out.
pub(crate) fn fill(c: &Connection, viewer: &Viewer, wanted: &[i64]) -> Result<Vec<i64>, Error> {
    let mut out = Vec::new();
    // A few at a time, as a large library fills a queue with its first artists.
    for some in wanted.chunks(10) {
        out.extend(held_by(c, viewer, some, true)?.0);
        if out.len() >= MAX_ENTRIES {
            break;
        }
    }
    out.truncate(MAX_ENTRIES);
    Ok(out)
}

/// Whether [`fill`] would find anything to play among these.
fn any_plays(c: &Connection, viewer: &Viewer, wanted: &[i64]) -> Result<bool, Error> {
    for some in wanted.chunks(10) {
        if !held_by(c, viewer, some, true)?.0.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// See [`expand`]; `any` takes however many there are.
fn held_by(c: &Connection, viewer: &Viewer, wanted: &[i64], any: bool) -> Result<(Vec<i64>, Vec<usize>), Error> {
    let (limits_sql, limit_args) = items::limits(viewer);
    let seen = format!("i.missing = 0 AND i.hidden = 0 AND ({limits_sql})");
    let sql = format!(
        "WITH RECURSIVE tree (root, depth, id, parent, kind, disc, number, year, sort) AS (
           SELECT asked.key, 0, i.id, 0, i.kind, i.disc_number, i.number, i.year, i.sort_title
           FROM json_each(?) asked JOIN items i ON i.id = asked.value
             LEFT JOIN items p ON p.id = i.parent_id LEFT JOIN items g ON g.id = p.parent_id
           WHERE {seen}
           UNION ALL
           SELECT tree.root, tree.depth + 1, i.id, tree.id, i.kind, i.disc_number, i.number, i.year, i.sort_title
           FROM tree JOIN items i ON i.parent_id = tree.id
             LEFT JOIN items p ON p.id = i.parent_id LEFT JOIN items g ON g.id = p.parent_id
           WHERE tree.kind IN ('show', 'season', 'artist', 'album') AND tree.depth < 3 AND i.kind <> 'extra'
             AND i.id NOT IN (SELECT item_id FROM item_links) AND {seen}
         )
         SELECT root, id, parent, kind, disc, number, year, sort FROM tree LIMIT {MAX_ROWS}"
    );
    let mut args = vec![Value::Text(serde_json::json!(wanted).to_string())];
    args.extend(limit_args.iter().cloned());
    args.extend(limit_args);
    let mut stmt = c.prepare(&sql)?;
    let mut rows = stmt.query(params_from_iter(&args))?;
    // By what was asked and what holds it; 0 holds what was asked itself.
    let mut held: HashMap<(i64, i64), Vec<Node>> = HashMap::new();
    let (mut read, mut playable) = (0, 0);
    while let Some(r) = rows.next()? {
        let node = Node {
            id: r.get(1)?,
            kind: r.get(3)?,
            disc: r.get(4)?,
            number: r.get(5)?,
            year: r.get(6)?,
            sort: r.get(7)?,
        };
        read += 1;
        playable += usize::from(node.plays());
        if !any && (playable > MAX_ENTRIES || read >= MAX_ROWS) {
            return Err(Error::Full);
        }
        held.entry((r.get(0)?, r.get(2)?)).or_default().push(node);
    }
    for beside in held.values_mut() {
        beside.sort_by(Node::beside);
    }
    let mut out = Vec::with_capacity(playable);
    let mut starts = Vec::with_capacity(wanted.len());
    for root in 0..wanted.len() as i64 {
        starts.push(out.len());
        gather(&held, root, 0, &mut out);
    }
    Ok((out, starts))
}

fn gather(held: &HashMap<(i64, i64), Vec<Node>>, root: i64, parent: i64, out: &mut Vec<i64>) {
    for node in held.get(&(root, parent)).into_iter().flatten() {
        if node.plays() {
            out.push(node.id);
        } else {
            gather(held, root, node.id, out);
        }
    }
}

/// Fills a queue anew. `start` is which of `wanted` plays first; left out, the first, or any of them when shuffled.
pub(super) fn start_over(
    c: &Connection,
    viewer: &Viewer,
    state: &mut State,
    wanted: &[i64],
    start: Option<usize>,
    shuffle: bool,
) -> Result<(), Error> {
    let (ids, starts) = expand(c, viewer, wanted)?;
    let chosen = start
        .map(|n| starts.get(n).copied().ok_or_else(|| Error::invalid("start", "There is no title at that index.")))
        .transpose()?;
    state.entries.clear();
    state.current = None;
    state.shuffle = false;
    state.fresh = 0;
    state.add(&ids, Place::End)?;
    if state.entries.is_empty() {
        return Ok(());
    }
    let first = match chosen {
        // One the viewer may not see is passed over, for what comes after it.
        Some(at) => at.min(state.entries.len() - 1),
        None if shuffle => any_of(state),
        None => 0,
    };
    state.current = Some(state.entries[first].id);
    if shuffle {
        // The one that starts plays first, and the others follow in a shuffled order.
        let chosen = state.entries.remove(first);
        state.entries.insert(0, chosen);
        state.set_shuffle(true);
    }
    Ok(())
}

/// The place of any one of the entries.
fn any_of(state: &State) -> usize {
    let seed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i64);
    let by_chance = |n: &usize| rank(seed, state.entries[*n].id);
    (0..state.entries.len()).min_by_key(by_chance).unwrap_or(0)
}

impl Library {
    /// Whether a list the viewer may see holds anything they may open and play: what `queue.play` would start.
    pub async fn collection_plays(&self, viewer: &Viewer, id: i64) -> Result<bool, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| any_plays(c, &viewer, &collections::all_titles(c, &viewer, id)?)).await
    }

    /// Puts a collection (a playlist) the viewer may see in their queue: the titles in it that they may see, in its order.
    pub async fn queue_collection(
        &self,
        viewer: &Viewer,
        if_match: i64,
        collection: i64,
        how: CollectionPlay,
    ) -> Result<Queue, Error> {
        self.edit(viewer, Some(if_match), move |c, viewer, state| {
            let found = collections::visible(c, viewer, collection)?;
            let listed = collections::page(c, viewer, &found, MAX_ENTRIES as i64 + 1, 0)?;
            if listed.len() > MAX_ENTRIES {
                return Err(Error::Full);
            }
            let ids: Vec<i64> = listed.iter().map(|i| i.id).collect();
            match how {
                CollectionPlay::Start { first, shuffle } => {
                    let start = first
                        .map(|id| {
                            let at = ids.iter().position(|i| *i == id);
                            at.ok_or_else(|| Error::invalid("startItem", "That title isn't in the collection."))
                        })
                        .transpose()?;
                    start_over(c, viewer, state, &ids, start, shuffle)?;
                }
                CollectionPlay::Add(place) => {
                    let (ids, _) = expand(c, viewer, &ids)?;
                    state.add(&ids, place)?;
                }
            }
            Ok(((), true))
        })
        .await
        .map(|(queue, ())| queue)
    }
}
