// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the "you" pages and the profiles pages share: the words for kinds of account and their pictures, and the data
//! source that answers both, for whoever is signed in.
//!
//! Unlike the administrator's screens, these are for everyone. Each source works out again who may see what: a person's
//! own account on `you/`, and on `profiles/` only the accounts they look after, never their own.

use std::sync::Arc;

use serde_json::Value;
use witty_client_api::types::{Account, AccountList};
use witty_screens::{ControlCondition, Item, SourceError, SourceRequest, SourceResult};
use wms_screens::{Ask, BoxFuture, Source};
use wms_words::isolate;

use crate::{Backend, Fault, Listing, Read, backend::get, parts::*, profiles, you};

/// The pictures an account can have: a shape the apps draw, in a colour. Nothing is ever uploaded.
pub(crate) const SHAPES: [(&str, &str); 15] = [
    ("star", "Star"),
    ("heart", "Heart"),
    ("moon", "Moon"),
    ("sun", "Sun"),
    ("bolt", "Bolt"),
    ("diamond", "Diamond"),
    ("crown", "Crown"),
    ("flower", "Flower"),
    ("music", "Music"),
    ("planet", "Planet"),
    ("paw", "Paw"),
    ("tree", "Tree"),
    ("rocket", "Rocket"),
    ("gamepad", "Gamepad"),
    ("book", "Book"),
];

/// The colours of a picture.
pub(crate) const COLOURS: [(&str, &str); 8] = [
    ("red", "Red"),
    ("orange", "Orange"),
    ("yellow", "Yellow"),
    ("green", "Green"),
    ("teal", "Teal"),
    ("blue", "Blue"),
    ("purple", "Purple"),
    ("pink", "Pink"),
];

/// A kind of account in words.
pub(crate) fn role_name(role: &str) -> &'static str {
    match role {
        "admin" => "Administrator",
        "adult" => "Adult",
        "kids" => "Kids",
        _ => "Guest",
    }
}

/// What an account is called around the app: somebody's name, so it is kept apart from the words around it.
pub(crate) fn shown_name(a: &Account) -> String {
    isolate(a.display_name.as_deref().filter(|n| !n.is_empty()).unwrap_or(&a.name))
}

/// The rows that choose a picture: a shape, or the first letter, and its colour. `initial` names the first choice.
pub(crate) fn picture_rows(a: &Account, initial: &str) -> Vec<Item> {
    let (shape, colour) = match &a.picture {
        Some(p) => (word(&p.shape), word(&p.colour)),
        None => (String::new(), "blue".to_owned()),
    };
    let mut shapes = vec![("", initial)];
    shapes.extend(SHAPES);
    let mut colour_control = select("colour", &colour, &COLOURS);
    // The colour is only for a shape.
    colour_control.show_if = Some(ControlCondition { name: "shape".into(), equals: Some("".into()), not: true });
    vec![
        with_control(
            item("shape", "Picture", "Shown on Who's watching and around the app"),
            select("shape", &shape, &shapes),
        ),
        with_control(item("colour", "Color", ""), colour_control),
    ]
}

/// The rows that set a new password: typed twice. A PIN of digits does for kids and guests.
pub(crate) fn new_password_rows(adult: bool, own: bool) -> Vec<Item> {
    let least = if adult { 8 } else { 4 };
    let mut new = password("new", false, "new-password");
    new.min_length = least;
    new.required = true;
    new.reveal = true;
    let mut again = password("again", false, "new-password");
    again.matches = "new".into();
    again.required = true;
    let (label, hint) = match (adult, own) {
        (true, true) => ("New password", format!("At least {least} characters.")),
        (true, false) => ("A new password", format!("At least {least} characters.")),
        (false, _) => ("A new password or PIN", format!("At least {least} characters or digits.")),
    };
    vec![with_control(item("new", label, &hint), new), with_control(item("again", "The same again", ""), again)]
}

/// The rows of the confirm form: the person's password, and their sign-in code when they have one.
pub(crate) fn confirm_rows(ask: &Ask) -> Vec<Item> {
    crate::confirm_items(ask)
}

/// The account a page or a command is about, when the person looks after it: one of theirs, never their own. Anyone
/// else's is "not found".
pub(crate) async fn looked_after(backend: &dyn Backend, ask: &Ask, id: &str) -> Result<Account, Fault> {
    let list: AccountList = get(backend, &ask.viewer, Read::Accounts).await?;
    let me = ask.viewer.account.id.to_string();
    list.accounts
        .into_iter()
        .find(|a| a.id == id && a.id != me)
        .ok_or_else(|| Fault::Unavailable("There's no such profile, or it isn't one you look after.".into()))
}

/// The data sources of the "you" and profiles pages.
pub struct People {
    backend: Arc<dyn Backend>,
}

impl People {
    /// The sources, over what the server's areas say.
    pub fn new(backend: Arc<dyn Backend>) -> Arc<People> {
        Arc::new(People { backend })
    }
}

impl Source for People {
    fn types(&self) -> &[&'static str] {
        &crate::declare::PEOPLE_SOURCE_TYPES
    }

    fn own_words(&self) -> bool {
        true
    }

    fn items<'a>(&'a self, ask: &'a Ask, req: SourceRequest) -> BoxFuture<'a, Result<SourceResult, SourceError>> {
        Box::pin(async move {
            let kind = req.source.get("type").and_then(Value::as_str).unwrap_or_default().to_owned();
            let backend = self.backend.as_ref();
            let listing: Result<Listing, Fault> = if kind == "server.youFound" {
                crate::find::items(backend, ask, false, req.filter.get("search").map_or("", String::as_str)).await
            } else if kind.starts_with("server.you") {
                you::items(backend, ask, &kind).await
            } else if kind.starts_with("server.profile") {
                // Only someone who may look after others has these, and only for the accounts they look after.
                if !ask.viewer.account.role.is_adult() {
                    return Err(SourceError::NotFound);
                }
                let account = req.source.get("account").and_then(Value::as_str).unwrap_or_default();
                {
                    let words = req.source.get("words").and_then(Value::as_str).unwrap_or_default();
                    profiles::items(backend, ask, &kind, account, words).await
                }
            } else {
                return Err(SourceError::NotFound);
            };
            match listing {
                Ok(l) => {
                    let total = l.items.len();
                    let items: Vec<Item> = l.items.into_iter().skip(req.offset).take(req.limit.max(1)).collect();
                    let more = req.offset + items.len() < total;
                    Ok(SourceResult { items, more, total, refresh_sec: l.refresh_sec, ..SourceResult::default() })
                }
                Err(Fault::Unavailable(_)) => Err(SourceError::NotFound),
                Err(fault) => Err(SourceError::Failed(fault.words().to_owned())),
            }
        })
    }
}
