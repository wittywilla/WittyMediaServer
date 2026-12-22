// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the owner's own metadata agents say when a scan describes a title (LIB-032). They are asked before the
//! services, in their order, until the title has a plot, a poster and genres, and only fill what is empty. What an
//! agent said is not replaced by a service.

use std::collections::BTreeSet;

use wms_metadata::Error;
use wms_metadata::merge::{self, MatchState, TitleKind, TitleState};
use wms_metadata::model::{Details, Source};

use super::run::{Inputs, fillable};
use super::{Sources, art};

/// What an agent may fill. A title keeps its own name: an agent says what it knows about it.
const FIELDS: [&str; 9] =
    ["overview", "tagline", "genres", "rating", "contentRating", "studios", "year", "poster", "backdrop"];

/// What came of asking.
pub(super) struct Asked {
    /// The title as it will be with these answers.
    pub state: TitleState,
    pub answers: Vec<Details>,
    pub asked: bool,
    pub failure: Option<String>,
}

/// Asks the agents that serve this title's library. `full` asks again about a title that has their answers.
pub(super) async fn ask(s: &Sources, inp: &Inputs, full: bool) -> Asked {
    let mut out = Asked { state: inp.title.state.clone(), answers: Vec::new(), asked: false, failure: None };
    let t = &inp.title.state;
    // An id in the name, or a person's choice, says what the title is; a rule that says `none` asks nobody.
    let settled = inp.named_id.is_some() || t.meta.match_state == MatchState::Manual || inp.rule_lookup == "none";
    if t.kind != TitleKind::Film || settled {
        return out;
    }
    if full {
        forget(&mut out.state);
    }
    let word = inp.lib.kind.as_str();
    for agent in s.meta.config().agents.iter().filter(|a| a.serves(word)) {
        if complete(&out.state) {
            break;
        }
        out.asked = true;
        let mut d = match s.meta.ask_agent(agent, &inp.file_name, inp.file_year, word).await {
            Ok(d) => d,
            Err(Error::NotFound) => continue,
            Err(e) => {
                out.failure = Some(format!("{}: {e}", agent.name));
                continue;
            }
        };
        // Pictures are kept now: an agent on the home network can't be reached by whoever looks at the page later.
        let wanted = wanted(&out.state, &d);
        for (field, slot) in [("poster", &mut d.poster), ("backdrop", &mut d.backdrop)] {
            if slot.is_empty() {
                continue;
            }
            let kept = if wanted.contains(field) { art::fetch_as(s, agent.picture(slot)).await } else { None };
            *slot = kept.unwrap_or_default();
        }
        apply(&mut out.state, &d);
        out.answers.push(d);
    }
    out
}

/// Whether nothing is left to ask an agent for. A frame of the video or a drawn poster is no poster.
fn complete(t: &TitleState) -> bool {
    let poster = !t.field("poster").is_empty() && !matches!(t.source_of("poster"), Some(Source::Frame | Source::Made));
    poster && !t.field("overview").is_empty() && !t.field("genres").is_empty()
}

/// The fields of an answer that the title takes.
fn wanted(t: &TitleState, d: &Details) -> BTreeSet<String> {
    let said = d.fields();
    let mut take = fillable(t, d);
    take.retain(|f| FIELDS.contains(&f.as_str()) && said.get(f).is_some_and(|v| !v.is_empty()));
    take
}

/// Forgets what agents said before, so that what they say now is taken.
fn forget(t: &mut TitleState) {
    for f in FIELDS {
        if matches!(t.source_of(f), Some(Source::Agent(_))) && !t.meta.locks.contains(f) && t.set_field(f, "").is_ok() {
            t.meta.sources.remove(f);
        }
    }
}

/// Fills a title's empty fields with what an agent said, and gives the running time it said, in minutes. The first
/// that answers is the title's match, unless it has one.
pub(super) fn apply(t: &mut TitleState, d: &Details) -> Option<i32> {
    let before = t.clone();
    // What this same agent said before gives way to what it says now.
    for f in FIELDS {
        let same = t.source_of(f) == d.source && d.source.is_some() && !t.meta.locks.contains(f);
        if same && d.fields().get(f).is_some_and(|v| !v.is_empty()) && t.set_field(f, "").is_ok() {
            t.meta.sources.remove(f);
        }
    }
    let only = wanted(t, d);
    let said = merge::apply_details(t, d, Some(&only));
    if before.provider.is_some() {
        t.provider.clone_from(&before.provider);
    }
    t.keep_locked(&before);
    said.runtime_min
}

/// Puts back what agents had said after a service's refresh.
pub(super) fn keep(t: &mut TitleState, before: &TitleState) {
    for f in FIELDS {
        let Some(source @ Source::Agent(_)) = before.source_of(f) else { continue };
        let value = before.field(f).to_string();
        if !value.is_empty() && t.set_field(f, &value).is_ok() {
            t.meta.sources.insert(f.to_string(), source);
        }
    }
}
