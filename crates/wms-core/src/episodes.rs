// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How a show's episodes are listed: the server's setting, and an administrator's own choice for one show. A
//! profile's own view of the page is part of its arrangement and comes before both.

use wms_db::rusqlite::{OptionalExtension, params};

use crate::{Core, Error, Viewer, events::Change};

/// How a show's episodes are listed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EpisodeLayout {
    /// Cards with a picture and a synopsis.
    #[default]
    Cards,
    /// A compact list.
    List,
}

impl EpisodeLayout {
    /// The word the database and WittyScreens use.
    pub fn word(self) -> &'static str {
        match self {
            EpisodeLayout::Cards => "cards",
            EpisodeLayout::List => "list",
        }
    }

    /// The layout a word names.
    pub fn from_word(word: &str) -> Option<EpisodeLayout> {
        [EpisodeLayout::Cards, EpisodeLayout::List].into_iter().find(|l| l.word() == word)
    }
}

impl Core {
    /// The layout an administrator chose for this show, if any.
    pub async fn show_layout(&self, show: i64) -> Result<Option<EpisodeLayout>, Error> {
        let read = self.inner.db.read(move |c| {
            let sql = "SELECT layout FROM show_layouts WHERE show_id = ?1";
            let word: Option<String> = c.query_row(sql, [show], |r| r.get(0)).optional()?;
            Ok::<_, Error>(word.as_deref().and_then(EpisodeLayout::from_word))
        });
        read.await
    }

    /// Chooses this show's layout, or with `None` leaves it to the server's setting again.
    pub async fn set_show_layout(
        &self,
        viewer: &Viewer,
        show: i64,
        layout: Option<EpisodeLayout>,
    ) -> Result<(), Error> {
        if !viewer.is_admin() {
            return Err(Error::NotAllowed("Choosing a show's layout takes an administrator."));
        }
        let write = self.inner.db.write(move |tx| {
            match layout {
                Some(layout) => tx.execute(
                    "INSERT INTO show_layouts (show_id, layout) VALUES (?1, ?2)
                     ON CONFLICT (show_id) DO UPDATE SET layout = ?2",
                    params![show, layout.word()],
                )?,
                None => tx.execute("DELETE FROM show_layouts WHERE show_id = ?1", [show])?,
            };
            Ok::<_, Error>(())
        });
        write.await?;
        self.tell(Change::Server);
        Ok(())
    }
}
