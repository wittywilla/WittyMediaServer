// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's name in colours, between the contract's words and the rules'.

use witty_client_api::types::*;
use wms_core as core;

pub(super) fn colour(c: core::Colour) -> NameColour {
    let plain = |kind| NameColour { kind, token: None, hex: None, stops: None, angle: None };
    match c {
        core::Colour::Fg => plain(NameColourKind::Fg),
        core::Colour::Accent => plain(NameColourKind::Accent),
        core::Colour::Token { token } => NameColour { token: Some(token), ..plain(NameColourKind::Token) },
        core::Colour::Static { hex } => NameColour { hex: Some(hex), ..plain(NameColourKind::Static) },
        core::Colour::Gradient { stops, angle } => {
            NameColour { stops: Some(stops), angle: Some(angle.into()), ..plain(NameColourKind::Gradient) }
        }
    }
}

/// What's missing is refused by the rules, which say what a colour of its kind needs.
pub(super) fn colour_of(c: NameColour) -> core::Colour {
    match c.kind {
        NameColourKind::Accent => core::Colour::Accent,
        NameColourKind::Token => core::Colour::Token { token: c.token.unwrap_or_default() },
        NameColourKind::Static => core::Colour::Static { hex: c.hex.unwrap_or_default() },
        NameColourKind::Gradient => core::Colour::Gradient {
            stops: c.stops.unwrap_or_default(),
            angle: u16::try_from(c.angle.unwrap_or(90)).unwrap_or(90),
        },
        NameColourKind::Fg | NameColourKind::Unknown => core::Colour::Fg,
    }
}

pub(super) fn name_part(p: core::Part) -> NamePart {
    NamePart { text: p.text, color: colour(p.color), bold: p.bold.then_some(true) }
}

pub(super) fn span(s: core::Span) -> NameSpan {
    let at = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
    NameSpan { from: at(s.from), to: at(s.to), color: colour(s.color), bold: s.bold.then_some(true) }
}

pub(super) fn span_of(s: NameSpan) -> core::Span {
    // The contract has kept them from 0 to 80.
    let at = |n: i32| usize::try_from(n).unwrap_or(0);
    core::Span { from: at(s.from), to: at(s.to), color: colour_of(s.color), bold: s.bold.unwrap_or(false) }
}

pub(super) fn mark_kind(k: core::MarkKind) -> NameMarkKind {
    match k {
        core::MarkKind::Letter => NameMarkKind::Letter,
        core::MarkKind::Initials => NameMarkKind::Initials,
        core::MarkKind::Text => NameMarkKind::Text,
        core::MarkKind::Image => NameMarkKind::Image,
    }
}

pub(super) fn mark_of(m: NameMark) -> core::Mark {
    let kind = match m.kind {
        NameMarkKind::Initials => core::MarkKind::Initials,
        NameMarkKind::Text => core::MarkKind::Text,
        NameMarkKind::Image => core::MarkKind::Image,
        NameMarkKind::Letter | NameMarkKind::Unknown => core::MarkKind::Letter,
    };
    core::Mark { kind, text: m.text }
}
