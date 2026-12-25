// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A title's skip markers outside of playing: what every source says, for a page that shows them, and the ones an
//! administrator sets.

use http::StatusCode;
use wms_api::{Outcome, Problem};
use wms_scan::markers::{Action, Kind, Marker, Source};

use super::*;
use crate::{App, Caller};

/// A marker as someone set it. A kind or an action this server doesn't know is refused, not guessed at.
fn marker(edit: MarkerEdit, at: usize) -> Result<Marker, Problem> {
    let unknown = |part: &str| {
        Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
            .detail("This server doesn't know that word.")
            .field(format!("/segments/{at}/{part}"))
    };
    let kind = match edit.kind {
        SegmentKind::Intro => Kind::Intro,
        SegmentKind::Recap => Kind::Recap,
        SegmentKind::Credits => Kind::Credits,
        SegmentKind::Commercial => Kind::Commercial,
        SegmentKind::Preview => Kind::Preview,
        SegmentKind::Postcredits => Kind::PostCredits,
        SegmentKind::Custom => Kind::Custom,
        SegmentKind::Unknown => return Err(unknown("kind")),
    };
    let mut m = Marker::new(kind, edit.start_ms, edit.end_ms.unwrap_or(0), Source::Manual);
    m.label = edit.label.unwrap_or_default();
    m.action = match edit.action {
        None => None,
        Some(SegmentAction::Button) => Some(Action::Button),
        Some(SegmentAction::Auto) => Some(Action::Auto),
        Some(SegmentAction::Mark) => Some(Action::Mark),
        Some(SegmentAction::Unknown) => return Err(unknown("action")),
    };
    Ok(m)
}

/// A marked stretch as the contract says it.
pub(super) fn segment(m: &Marker) -> PlaybackSegment {
    PlaybackSegment {
        kind: match m.kind {
            Kind::Intro => SegmentKind::Intro,
            Kind::Recap => SegmentKind::Recap,
            Kind::Credits => SegmentKind::Credits,
            Kind::Commercial => SegmentKind::Commercial,
            Kind::Preview => SegmentKind::Preview,
            Kind::PostCredits => SegmentKind::Postcredits,
            Kind::Custom => SegmentKind::Custom,
        },
        start_ms: m.start_ms,
        end_ms: m.end_ms,
        action: Some(match m.action {
            Some(Action::Auto) => SegmentAction::Auto,
            Some(Action::Mark) => SegmentAction::Mark,
            Some(Action::Button) => SegmentAction::Button,
            None if m.kind == Kind::PostCredits => SegmentAction::Mark,
            None => SegmentAction::Button,
        }),
        source: Some(m.source.as_str().to_owned()),
        label: (!m.label.is_empty()).then(|| m.label.clone()),
    }
}

impl App {
    pub(super) async fn markers_answer(&self, caller: &Caller, item_id: &str) -> Outcome<ItemMarkers> {
        let item = number(item_id)?;
        let title = self.library.item(caller.viewer()?, item).await.map_err(library_problem)?;
        let info = self.library.wittyinfo_playback(item).await.map_err(library_problem)?;
        let merged = self.library.merged_markers(item, &info, title.runtime_ms).await.map_err(library_problem)?;
        Ok(ItemMarkers {
            manual: merged.segments.iter().any(|m| m.source == Source::Manual),
            segments: merged.segments.iter().map(segment).collect(),
        }
        .into())
    }

    pub(super) async fn markers_set(
        &self,
        caller: &Caller,
        item_id: &str,
        segments: Vec<MarkerEdit>,
    ) -> Outcome<ItemMarkers> {
        let item = number(item_id)?;
        self.library.item(caller.viewer()?, item).await.map_err(library_problem)?;
        let ranges = segments.into_iter().enumerate().map(|(at, s)| marker(s, at)).collect::<Result<_, _>>()?;
        self.library.set_manual_markers(item, ranges).await.map_err(library_problem)?;
        self.markers_answer(caller, item_id).await
    }
}
