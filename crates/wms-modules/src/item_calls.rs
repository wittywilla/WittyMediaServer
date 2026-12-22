// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What modules ask about the library's items: lists of them, what people have watched of them, whether a person's
//! limits allow them, and their pictures. The library gives the answers ([`crate::Library`]); this checks what was
//! asked, and that the module may know.

use crate::{
    Inner, Person,
    host::Call,
    transcode::{mismatch, none},
};
use axum::{
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use std::sync::Arc;
use tokio::io::AsyncReadExt;
use witty_api::{
    Problem,
    host::{Allowed, AllowedRequest, Item, ItemPage, ListItemsParams, RatingsAllowed, RatingsAllowedRequest},
};

/// The most items a call can name, and the most of a page.
const MOST_ITEMS: usize = 500;
/// How many a page holds when the module doesn't say.
const A_PAGE: usize = 100;
/// The most people `watchedBy` can name.
const MOST_PEOPLE: usize = 50;
/// The most ratings one call checks.
const MOST_RATINGS: usize = 200;

/// Which items a module asks for, checked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemsAsk {
    /// Only this library's.
    pub library: Option<String>,
    /// Only this kind.
    pub kind: Option<String>,
    /// Only those these words find.
    pub q: Option<String>,
    /// Only these, in this order; those that aren't there are left out.
    pub ids: Option<Vec<String>>,
    /// The most items to answer with, 1 to 500.
    pub limit: usize,
    /// Where the page starts: what the page before it gave as its `next`.
    pub cursor: Option<String>,
    /// Whether the items need their detail.
    pub detail: bool,
}

/// The ids in a list separated by commas.
fn listed(s: &str) -> Vec<&str> {
    s.split(',').map(str::trim).filter(|s| !s.is_empty()).collect()
}

impl ItemsAsk {
    fn read(q: ListItemsParams) -> Result<ItemsAsk, Problem> {
        let ids: Option<Vec<String>> = q.ids.map(|s| listed(&s).into_iter().map(Into::into).collect());
        if ids.as_ref().is_some_and(|i| i.len() > MOST_ITEMS) {
            return Err(mismatch(format!("ids names at most {MOST_ITEMS} items")));
        }
        let limit = match q.limit {
            None => A_PAGE,
            Some(n) => usize::try_from(n).ok().filter(|n| *n > 0).ok_or_else(|| mismatch("limit is 1 or more"))?,
        };
        let some = |s: Option<String>| s.filter(|s| !s.trim().is_empty());
        Ok(ItemsAsk {
            library: some(q.library),
            kind: some(q.kind),
            q: some(q.q),
            ids,
            limit: limit.min(MOST_ITEMS),
            cursor: some(q.cursor),
            detail: q.detail == Some(true),
        })
    }
}

impl Inner {
    /// `listItems`.
    pub(crate) async fn list_items(&self, c: &Call, mut q: ListItemsParams) -> Result<ItemPage, Problem> {
        let people = self.watchers(c, q.watched_by.take()).await?;
        let ask = ItemsAsk::read(q)?;
        if ask.ids.as_ref().is_some_and(Vec::is_empty) {
            return Ok(ItemPage::default());
        }
        let mut page = self.library("the library's items")?.items(&ask, c.person.as_ref()).await?;
        if !ask.detail {
            page.items.iter_mut().for_each(|i| i.detail = None);
        }
        self.add_watched(&mut page.items, &people).await?;
        Ok(page)
    }

    /// The people `watchedBy` names. What people have watched takes a permission of its own.
    pub(crate) async fn watchers(&self, c: &Call, watched_by: Option<String>) -> Result<Vec<i64>, Problem> {
        let Some(said) = watched_by else { return Ok(Vec::new()) };
        if !c.capabilities.iter().any(|x| x == "history.read") {
            let why = "watchedBy tells what people have watched, which takes history.read";
            return Err(Problem::new(403, "WM2003", "The module may not do this", why)
                .fix("Ask for history.read in the manifest."));
        }
        let ids = listed(&said);
        if ids.len() > MOST_PEOPLE {
            return Err(mismatch(format!("watchedBy names at most {MOST_PEOPLE} people")));
        }
        let mut people = Vec::with_capacity(ids.len());
        for id in ids {
            let id = id.parse().map_err(|_| mismatch("watchedBy is people's ids, separated by commas"))?;
            self.server().await?.person(id).await?;
            people.push(id);
        }
        Ok(people)
    }

    /// Adds to each item what these people have watched of it.
    pub(crate) async fn add_watched(&self, items: &mut [Item], people: &[i64]) -> Result<(), Problem> {
        if people.is_empty() || items.is_empty() {
            return Ok(());
        }
        let ids: Vec<String> = items.iter().map(|i| i.id.clone()).collect();
        let watched = self.library("what people have watched")?.watched(&ids, people).await?;
        for (item, watched) in items.iter_mut().zip(watched) {
            item.watched = watched;
        }
        Ok(())
    }

    /// `itemsAllowed`.
    pub(crate) async fn items_allowed(&self, b: AllowedRequest) -> Result<Allowed, Problem> {
        if b.items.len() > MOST_ITEMS {
            return Err(mismatch(format!("items names at most {MOST_ITEMS} items")));
        }
        let person: Person = self.server().await?.person(b.person).await?;
        Ok(Allowed { allowed: self.library("the library's items")?.allowed(&b.items, &person).await? })
    }

    /// `ratingsAllowed`.
    pub(crate) async fn ratings_allowed(&self, b: RatingsAllowedRequest) -> Result<RatingsAllowed, Problem> {
        if !(1..=MOST_RATINGS).contains(&b.ratings.len()) {
            return Err(mismatch(format!("ratings holds 1 to {MOST_RATINGS} ratings")));
        }
        if let Some(r) = b.ratings.iter().find(|r| !matches!(r.system.as_str(), "us-tv" | "mpaa" | "age")) {
            return Err(mismatch(format!("{} is no rating system: they are us-tv, mpaa and age", r.system)));
        }
        Ok(RatingsAllowed { allowed: self.server().await?.ratings_allowed(b.person, b.ratings).await? })
    }

    /// `getPicture`: the picture's file as it is.
    pub(crate) async fn get_picture(self: &Arc<Self>, asked: &HeaderMap, id: &str) -> Result<Response, Problem> {
        let gone = || none(&format!("the picture {id}"));
        let path = self.library("a picture")?.picture(id).await?.ok_or_else(gone)?;
        let mut file = tokio::fs::File::open(&path).await.map_err(|_| gone())?;
        let about = file.metadata().await.map_err(|_| gone())?;
        let changed = about.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        let tag = format!("\"{:x}-{:x}\"", about.len(), changed.map_or(0, |d| d.as_millis()));
        if asked.get(header::IF_NONE_MATCH).is_some_and(|v| v.as_bytes() == tag.as_bytes()) {
            return Ok((StatusCode::NOT_MODIFIED, [(header::ETAG, tag)]).into_response());
        }
        let mut bytes = Vec::with_capacity(usize::try_from(about.len()).unwrap_or(0));
        file.read_to_end(&mut bytes).await.map_err(|_| gone())?;
        let kind = picture_type(&bytes).ok_or_else(gone)?;
        Ok(([(header::CONTENT_TYPE, kind.to_owned()), (header::ETAG, tag)], bytes).into_response())
    }
}

/// What kind of picture these bytes are; None for anything else, which isn't given out as one.
fn picture_type(b: &[u8]) -> Option<&'static str> {
    match b {
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        [_, _, _, _, b'f', b't', b'y', b'p', b'a', b'v', b'i', b'f' | b's', ..] => Some("image/avif"),
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn what_is_asked_for_is_read() {
        let ask = |q: ListItemsParams| ItemsAsk::read(q);
        let plain = ask(ListItemsParams::default()).unwrap();
        assert_eq!(plain, ItemsAsk { limit: 100, ..Default::default() });
        let q = ListItemsParams {
            ids: Some(" 4, 2,,9 ".into()),
            limit: Some(9000),
            kind: Some(" ".into()),
            ..Default::default()
        };
        let some = ask(q).unwrap();
        assert_eq!((some.ids.unwrap(), some.limit, some.kind), (vec!["4".into(), "2".into(), "9".into()], 500, None));
        assert_eq!(ask(ListItemsParams { limit: Some(0), ..Default::default() }).unwrap_err().status, 400);
        let many = vec!["1"; 501].join(",");
        assert_eq!(ask(ListItemsParams { ids: Some(many), ..Default::default() }).unwrap_err().status, 400);
    }

    #[test]
    fn only_pictures_are_given_out_as_pictures() {
        assert_eq!(picture_type(&[0xff, 0xd8, 0xff, 0xe0]), Some("image/jpeg"));
        assert_eq!(picture_type(b"\x89PNG\r\n\x1a\n"), Some("image/png"));
        assert_eq!(picture_type(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(picture_type(b"<svg onload=x>"), None);
    }
}
