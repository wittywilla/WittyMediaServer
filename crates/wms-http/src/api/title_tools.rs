// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the pages around one title need: its cast and crew to read and edit, the share links it is in, and whether the
//! person asking liked it.

use wms_api::{Outcome, server::TitleToolsApi};
use wms_core::Viewer;
use wms_library as lib;

use super::share::{share, share_problem};
use super::*;
use crate::{App, Caller};

fn some(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

fn credit(c: lib::Credit) -> TitleCredit {
    TitleCredit {
        person_id: c.person.to_string(),
        name: c.name,
        has_photo: c.photo,
        role: match c.role.as_str() {
            "cast" => TitleCreditRole::Cast,
            "guest" => TitleCreditRole::Guest,
            _ => TitleCreditRole::Crew,
        },
        character: some(c.character),
        department: some(c.department),
        job: some(c.job),
    }
}

fn line(n: usize, c: TitleCreditInput) -> Result<lib::CastLine, Problem> {
    let person = c.person_id.map(|id| id.parse::<i64>()).transpose().map_err(|_| {
        library_problem(lib::Error::invalid(format!("credits/{n}/personId"), "That person isn't here any more."))
    })?;
    Ok(lib::CastLine {
        person,
        name: c.name,
        role: match c.role {
            TitleCreditRole::Cast => lib::CastRole::Cast,
            TitleCreditRole::Guest => lib::CastRole::Guest,
            TitleCreditRole::Crew => lib::CastRole::Crew,
            // The contract's checks have refused it already.
            TitleCreditRole::Unknown => {
                return Err(library_problem(lib::Error::invalid(
                    format!("credits/{n}/role"),
                    "Choose cast, guest or crew.",
                )));
            }
        },
        department: c.department.unwrap_or_default(),
        job: c.job.unwrap_or_default(),
        character: c.character.unwrap_or_default(),
    })
}

impl App {
    async fn credits_now(&self, viewer: &Viewer, item: i64) -> Result<TitleCredits, Problem> {
        let credits = self.library.credits(viewer, item).await.map_err(library_problem)?;
        let edited = self.library.cast_edited(viewer, item).await.map_err(library_problem)?;
        Ok(TitleCredits { credits: credits.into_iter().map(credit).collect(), edited })
    }

    /// The answer to a change of the cast, once it is saved beside the media where that is allowed. A failure there is
    /// the file system's trouble, not a reason to refuse what was just kept.
    async fn credits_saved(&self, viewer: &Viewer, item: i64, batch: String) -> Result<TitleCreditsSaved, Problem> {
        match self.scan.sources().await {
            Ok(sources) => {
                if let Err(error) = self.library.save_item_metadata(item, &sources).await {
                    tracing::warn!(item, %error, "a title's cast couldn't be saved beside its media");
                }
            }
            Err(error) => tracing::warn!(item, %error, "a title's cast couldn't be saved beside its media"),
        }
        let TitleCredits { credits, edited } = self.credits_now(viewer, item).await?;
        Ok(TitleCreditsSaved { credits, edited, batch })
    }
}

impl TitleToolsApi for App {
    async fn get_title_credits(&self, caller: Caller, item_id: String) -> Outcome<TitleCredits> {
        Ok(self.credits_now(caller.viewer()?, number(&item_id)?).await?.into())
    }

    async fn set_title_credits(
        &self,
        caller: Caller,
        item_id: String,
        body: TitleCreditsInput,
    ) -> Outcome<TitleCreditsSaved> {
        let (viewer, item) = (caller.viewer()?, number(&item_id)?);
        let lines = body.credits.into_iter().enumerate().map(|(n, c)| line(n, c)).collect::<Result<Vec<_>, _>>()?;
        let batch = self.library.edit_cast(viewer, item, lines).await.map_err(library_problem)?;
        Ok(self.credits_saved(viewer, item, batch).await?.into())
    }

    async fn reset_title_credits(&self, caller: Caller, item_id: String) -> Outcome<TitleCreditsSaved> {
        let (viewer, item) = (caller.viewer()?, number(&item_id)?);
        let batch = self.library.reset_cast(viewer, item).await.map_err(library_problem)?;
        Ok(self.credits_saved(viewer, item, batch).await?.into())
    }

    async fn list_title_shares(&self, caller: Caller, item_id: String) -> Outcome<ShareList> {
        let (viewer, item) = (caller.viewer()?, number(&item_id)?);
        let links = self.share_links()?.of_title(viewer, item).await.map_err(share_problem)?;
        Ok(ShareList { shares: links.into_iter().map(share).collect() }.into())
    }

    async fn list_my_reactions(&self, caller: Caller, query: ListMyReactionsQuery) -> Outcome<TitleReactions> {
        // An id that isn't a number is a title nobody has, which is left out like any other.
        let ids = query.ids.split(',').filter_map(|id| id.trim().parse().ok()).collect();
        let found = self.library.reactions(caller.viewer()?, ids).await.map_err(library_problem)?;
        let reactions = found
            .into_iter()
            .map(|(id, value)| TitleReaction { item_id: id.to_string(), value: i32::try_from(value).unwrap_or(0) })
            .collect();
        Ok(TitleReactions { reactions }.into())
    }
}
