// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Deleting and turning photos, and the titles before and after one.

use wms_api::{Outcome, Problem, server::PhotosApi};
use wms_library as lib;

use super::*;
use crate::{App, Caller};

/// The setting that has to be on before any file is deleted. Off until the owner turns it on.
const ALLOW_DELETING: &str = "allowDeletingFiles";

/// Where to look, from the `in` of an address.
fn place(text: Option<&str>) -> Result<lib::NeighbourPlace, Problem> {
    let bad = || {
        Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
            .detail("in is library, or album: or collection: and a number.")
            .field("/in")
    };
    let id = |n: &str| n.parse::<i64>().map_err(|_| bad());
    match text {
        None | Some("library") => Ok(lib::NeighbourPlace::Library),
        Some(t) => match t.split_once(':') {
            Some(("album", n)) => Ok(lib::NeighbourPlace::Album(id(n)?)),
            Some(("collection", n)) => Ok(lib::NeighbourPlace::Collection(id(n)?)),
            _ => Err(bad()),
        },
    }
}

fn order(sort: NeighbourSort) -> Option<lib::NeighbourOrder> {
    match sort {
        NeighbourSort::Title => Some(lib::NeighbourOrder::By(lib::Sort::Title)),
        NeighbourSort::Added => Some(lib::NeighbourOrder::By(lib::Sort::Added)),
        NeighbourSort::Released => Some(lib::NeighbourOrder::By(lib::Sort::Released)),
        NeighbourSort::Rating => Some(lib::NeighbourOrder::By(lib::Sort::Rating)),
        NeighbourSort::Runtime => Some(lib::NeighbourOrder::By(lib::Sort::Runtime)),
        NeighbourSort::Taken => Some(lib::NeighbourOrder::Taken),
        NeighbourSort::Unknown => None,
    }
}

impl PhotosApi for App {
    async fn list_photo_people(&self, caller: Caller, query: ListPhotoPeopleQuery) -> Outcome<PhotoPeople> {
        let viewer = caller.viewer()?;
        let library = query.library.as_deref().map(number).transpose()?;
        if library.is_some_and(|l| !viewer.limits.allows_library(l)) {
            return Err(Problem::not_found());
        }
        let found = self.library.photo_people(viewer, library).await.map_err(library_problem)?;
        let people = found.into_iter().map(|p| PhotoPerson {
            name: p.name,
            photos: i32::try_from(p.photos).unwrap_or(i32::MAX),
            pictures: Some(Pictures {
                poster: Some(format!("{}-poster", p.newest)),
                backdrop: None,
                logo: None,
                thumbnail: None,
            }),
        });
        Ok(PhotoPeople { people: people.collect() }.into())
    }

    async fn delete_photo_file(&self, caller: Caller, item_id: String) -> Outcome<()> {
        let viewer = caller.viewer()?;
        if !viewer.account.role.is_adult() {
            return Err(problem(core::Error::NotAllowed("Only adults can delete files.")));
        }
        let kept = self.core.stored(vec![ALLOW_DELETING.into()]).await.map_err(problem)?;
        if kept.get(ALLOW_DELETING).map(String::as_str) != Some("1") {
            return Err(Problem::new(
                StatusCode::FORBIDDEN,
                "delete_off",
                "Deleting files is turned off on this server",
            ));
        }
        self.library.delete_photo(viewer, number(&item_id)?).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn rotate_photo(&self, caller: Caller, item_id: String, body: PhotoRotate) -> Outcome<PhotoRotation> {
        let viewer = caller.viewer()?;
        let rotation =
            self.library.turn_photo(viewer, number(&item_id)?, body.degrees.into()).await.map_err(library_problem)?;
        Ok(PhotoRotation { rotation: i32::try_from(rotation).unwrap_or(0) }.into())
    }

    async fn get_item_neighbours(
        &self,
        caller: Caller,
        item_id: String,
        query: GetItemNeighboursQuery,
    ) -> Outcome<ItemNeighbours> {
        let viewer = caller.viewer()?;
        let place = place(query.r#in.as_deref())?;
        let order = query.sort.and_then(order);
        let descending = query.descending.unwrap_or(false);
        let (previous, next) = self
            .library
            .neighbours(viewer, number(&item_id)?, place, order, descending)
            .await
            .map_err(library_problem)?;
        let told = self.told_modules(viewer);
        let ids: Vec<i64> = previous.iter().chain(&next).map(|i| i.id).collect();
        let mut kept = self.library.progress_of(viewer, &ids).await.map_err(library_problem)?;
        let mut shown = |i: lib::Item| {
            let started = kept.remove(&i.id).map(super::items::progress);
            super::items::item(i, started, told.as_deref())
        };
        let previous = previous.map(&mut shown);
        let next = next.map(&mut shown);
        Ok(ItemNeighbours { previous, next }.into())
    }
}
