// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which way a show's page lists its episodes. An administrator's choice for the show comes before the page's own
//! `style`, and that before the server's setting. The renderer puts a profile's own `view` over all of them.

use witty_screens as ws;

use crate::{Ask, Error, Screens};

/// The component that lists a show's episodes, and the property that says how.
const EPISODES: &str = "SeasonList";
const STYLE: &str = "style";

impl Screens {
    /// Writes the layout in force into the page's lists of episodes.
    pub(crate) async fn lay_out_episodes(
        &self,
        ask: &Ask,
        about: Option<&String>,
        page: &mut ws::Page,
    ) -> Result<(), Error> {
        let lists = |s: &[ws::Section]| any(s);
        if !lists(&page.sections) && !page.variants.iter().any(|v| lists(&v.sections)) {
            return Ok(());
        }
        let own = match show(about, ask) {
            Some(show) => self.0.core.show_layout(show).await?,
            None => None,
        };
        let usual = self.0.core.settings().await?.episode_layout;
        let others = page.variants.iter_mut().map(|v| &mut v.sections);
        for sections in std::iter::once(&mut page.sections).chain(others) {
            set(sections, own.map(wms_core::EpisodeLayout::word), usual.word());
        }
        Ok(())
    }
}

/// The number of the show a page is about, 7 or show-7: what the page knows its show by (a season's page is opened with
/// the season's own number), else the `show` or `item` it was opened with.
fn show(about: Option<&String>, ask: &Ask) -> Option<i64> {
    let named = about.or_else(|| ask.params.get("show")).or_else(|| ask.params.get("item"))?;
    named.strip_prefix("show-").unwrap_or(named).parse().ok()
}

fn any(sections: &[ws::Section]) -> bool {
    sections.iter().any(|s| s.component == EPISODES || any(&s.children))
}

fn set(sections: &mut [ws::Section], own: Option<&str>, usual: &str) {
    for s in sections {
        if s.component == EPISODES {
            if let Some(own) = own {
                s.props.insert(STYLE.into(), own.into());
            } else if !s.props.contains_key(STYLE) {
                s.props.insert(STYLE.into(), usual.into());
            }
        }
        set(&mut s.children, own, usual);
    }
}
