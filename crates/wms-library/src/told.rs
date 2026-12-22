// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What only a title's own page tells: who described it, what the viewer said of it, and where its file is.

use wms_core::Viewer;
use wms_db::rusqlite::{OptionalExtension, params};
use wms_metadata::model::Source;

use crate::{Error, Library, items};

/// The metadata service a title's details come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescribedBy {
    /// Its short name, such as `tmdb`. `agent` for a custom one: the agent's own id stays here.
    pub provider: String,
    /// What people call it.
    pub name: String,
}

/// What a title's own page tells beside the title.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Told {
    /// Who described it, or the show it is of.
    pub described_by: Option<DescribedBy>,
    /// The viewer's own like (1) or dislike (-1); 0 for neither.
    pub reaction: i64,
    /// Where its first file is. Only ever set for an administrator.
    pub path: Option<String>,
}

/// The service behind a stored source. A source that isn't a service (a file's name, an NFO) described nothing.
fn service(source: &Source) -> Option<DescribedBy> {
    let provider = match source {
        Source::Tmdb | Source::TmdbTv => "tmdb".to_owned(),
        Source::Agent(_) => "agent".to_owned(),
        Source::Tvdb | Source::Tvmaze | Source::Anilist | Source::Wikidata => source.as_str(),
        _ => return None,
    };
    Some(DescribedBy { provider, name: source.label() })
}

impl Library {
    /// What a title's own page tells beside the title itself. Not found when the viewer may not see it.
    pub async fn item_told(&self, viewer: &Viewer, id: i64) -> Result<Told, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                items::get(c, &viewer, id)?;
                // Its own match, else that of what holds it: a match is kept on the show, not on each episode.
                let sql = format!(
                    "SELECT coalesce(nullif(a.provider, ''), nullif(b.provider, ''), nullif(d.provider, ''))
                     FROM {} LEFT JOIN item_meta a ON a.item_id = i.id LEFT JOIN item_meta b ON b.item_id = p.id
                     LEFT JOIN item_meta d ON d.item_id = g.id WHERE i.id = ?1",
                    items::FROM
                );
                let provider: Option<String> =
                    c.prepare_cached(&sql)?.query_row([id], |r| r.get(0)).optional()?.flatten();
                let reaction = c
                    .prepare_cached("SELECT value FROM item_reactions WHERE account_id = ?1 AND item_id = ?2")?
                    .query_row(params![viewer.account.id, id], |r| r.get(0))
                    .optional()?
                    .unwrap_or(0);
                // Where things are on the server's computer is for whoever runs it.
                let path = if viewer.is_admin() {
                    c.prepare_cached(
                        "SELECT path FROM media_files WHERE item_id = ?1 AND missing = 0 ORDER BY part LIMIT 1",
                    )?
                    .query_row([id], |r| r.get(0))
                    .optional()?
                } else {
                    None
                };
                Ok(Told { described_by: provider.and_then(|p| service(&Source::parse(&p))), reaction, path })
            })
            .await
    }
}
