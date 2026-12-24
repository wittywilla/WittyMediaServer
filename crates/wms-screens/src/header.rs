// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server adds to a title's header: how much is left of one someone is part way through, as one more of the
//! facts under its name, so every app that draws the facts says it.

use serde_json::{Value, json};
use witty_screens as ws;

/// The component at the top of a title's page.
pub(crate) const COMPONENT: &str = "DetailHeader";

/// The fact's id, which is one of those whose words are translated.
const LEFT: &str = "remaining";

/// Adds the time left to each header of a rendered page. The title is asked for only when a header shows that it was
/// started.
pub(crate) fn in_page(node: &mut ws::Node, resolver: Option<&dyn ws::Resolver>) {
    if node.component == COMPONENT {
        time_left(&mut node.props, resolver);
    }
    for child in &mut node.children {
        in_page(child, resolver);
    }
}

/// Adds the time left to a header's facts, when its title is part way through.
pub(crate) fn time_left(props: &mut ws::Props, resolver: Option<&dyn ws::Resolver>) {
    if !props.contains_key("progress") {
        return;
    }
    // A title that can't be told any more has a header without this.
    if let Some(Ok(about)) = resolver.map(|r| r.subject()) {
        add(props, ws::remaining(&about));
    }
}

fn add(props: &mut ws::Props, left: String) {
    if left.is_empty() {
        return;
    }
    let facts = props.entry("facts").or_insert_with(|| Value::Array(Vec::new()));
    if let Some(facts) = facts.as_array_mut() {
        facts.push(json!({"id": LEFT, "value": left}));
    }
}
