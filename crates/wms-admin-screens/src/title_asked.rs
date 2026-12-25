// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A profile asks for one title: the page its parents answer on, and what the profile sees of it.

use serde_json::json;
use witty_client_api::types::{
    Account, AskedMatch, AskedTitle, AskedTitles, ItemKind, ItemPage, TimeAsked, TitleRequest, TitleRequestState,
    TitleRequests,
};
use witty_screens::{Item, Page, Section};
use wms_screens::Ask;
use wms_words::isolate;

use crate::{
    Fault,
    backend::{Backend, Read, get},
    fault_page,
    looking_after::{can_choose, in_hex, typed},
    parts::*,
    people::{looked_after, shown_name},
};

const TITLE: &str = "Asked for";

/// The page that shows what is found for other words of a parent's, for one request.
pub fn asked_found_at(account: &str, request: &str, typed: &str) -> String {
    to_page(&format!("profiles/{account}/asked/{request}-{}", in_hex(typed)))
}

/// The title a request is about, with a way to say yes to it.
fn match_row(m: &AskedMatch, account: &str, request: &str, rated: bool, one: bool) -> Item {
    let what = match m.kind {
        ItemKind::Show => "Show",
        ItemKind::Episode => "Episode",
        ItemKind::Movie => "Film",
        ItemKind::Book => "Book",
        ItemKind::Comic => "Comic",
        _ => "Video",
    };
    let mut about = vec![what.to_owned()];
    about.extend(m.year.map(|y| y.to_string()));
    if rated {
        about.push(m.rating.as_deref().map_or_else(|| "No age rating".to_owned(), isolate));
    }
    let mut it = item(&format!("title-{}", m.id), &isolate(&m.title), &about.join(" · "));
    it.images.insert("poster".into(), format!("/api/v2/pictures/{}-poster", m.id));
    // The only title it can be is answered with the buttons under it.
    if one {
        return it;
    }
    let yes = |answer: &str| {
        let params = json!({"account": account, "request": request, "answer": answer, "title": m.id});
        command("profiles.answerTitle", params, "")
    };
    let mut answers = Vec::new();
    if !m.only_today {
        answers.push(("once", "Yes, this once", yes("once")));
    }
    answers.push(("today", "Yes, for today", yes("today")));
    with_actions(it, answers)
}

/// The form that looks for another title. The control's name says for which request.
fn look_for(account: &str, request: &str) -> Section {
    let id = format!("find-{request}");
    let rows =
        list(&format!("{id}-rows"), "", "server.profileAskedFind", json!({"account": account, "words": request}), "");
    form(&id, "Which title is it?", "profiles.askedFind", account, "Find", vec![rows])
}

fn refuse(account: &str, request: &str, label: &str, variant: &str) -> Section {
    let params = json!({"account": account, "request": request, "answer": "no"});
    button(&format!("no-{request}"), label, "profiles.answerTitle", params, "", variant)
}

fn how_long(r: &TitleRequest) -> &'static str {
    if r.once == Some(true) { "for this once" } else { "for today" }
}

/// One request on the parents' page.
fn asked(a: &AskedTitle, account: &Account) -> Section {
    let (r, id) = (&a.request, account.id.as_str());
    let words = isolate(&r.words);
    let name = shown_name(account);
    let mut s = Vec::new();
    match r.state {
        TitleRequestState::Waiting => {
            s.push(text(&format!("asked-{}", r.id), "title", &format!("{name} asks for \"{words}\"")));
            let source = json!({"account": id, "words": r.id});
            s.push(list(
                &format!("matches-{}", r.id),
                "",
                "server.profileAsked",
                source,
                "Nothing here is called that. Look for it by another name, or say no.",
            ));
            let mut answers = Vec::new();
            if let [only] = a.matches.as_slice() {
                let yes = |answer: &str, label: &str, variant: &str| {
                    let params = json!({"account": id, "request": r.id, "answer": answer, "title": only.id});
                    button(&format!("{answer}-{}", r.id), label, "profiles.answerTitle", params, "", variant)
                };
                if !only.only_today {
                    answers.push(yes("once", "Yes, this once", "primary"));
                }
                let today = if only.only_today { "primary" } else { "secondary" };
                answers.push(yes("today", "Yes, for today", today));
            }
            if a.matches.is_empty() {
                s.push(look_for(id, &r.id));
            } else {
                let to = to_page(&format!("profiles/{id}/asked/{}-", r.id));
                let other = json!({"label": "It's another title", "variant": "ghost", "to": to});
                answers.push(section(&format!("other-{}", r.id), "Button", other));
            }
            answers.push(refuse(id, &r.id, "Not now", "ghost"));
            s.push(row(&format!("answers-{}", r.id), answers));
        }
        TitleRequestState::Yes => {
            let title = a.given.as_ref().map_or_else(|| words.clone(), |g| isolate(&g.title));
            s.push(text(&format!("asked-{}", r.id), "title", &title));
            s.push(text(&format!("how-{}", r.id), "body", &format!("{name} has it {}.", how_long(r))));
            s.push(row(&format!("answers-{}", r.id), vec![refuse(id, &r.id, "Take it back", "secondary")]));
        }
        _ => {
            let said = if r.state == TitleRequestState::No { "You said no for now." } else { "This is over." };
            s.push(text(&format!("asked-{}", r.id), "body", &format!("\"{words}\"")));
            s.push(text(&format!("how-{}", r.id), "caption", said));
        }
    }
    holding(&format!("request-{}", r.id), "Stack", json!({"gap": "s"}), s)
}

/// The page `profiles/<id>/asked`, and `profiles/<id>/asked/<request>-<words>` with what was found for other words.
pub(crate) async fn page(backend: &dyn Backend, ask: &Ask, id: &str, found: Option<&str>) -> Option<Page> {
    let account = match looked_after(backend, ask, id).await {
        Ok(a) => a,
        Err(Fault::Unavailable(_)) => return None,
        Err(fault) => return Some(fault_page("profile-asked", TITLE, "user", &fault, "")),
    };
    let all: AskedTitles = match get(backend, &ask.viewer, Read::TitlesAsked(id.to_owned())).await {
        Ok(all) => all,
        Err(fault) => return Some(fault_page("profile-asked", TITLE, "user", &fault, "")),
    };
    let mut s = Vec::new();
    if let Some(found) = found {
        let (request, words) = found.split_once('-')?;
        // Without words yet, there is only the form.
        let words = if words.is_empty() { None } else { Some(typed(words)?) };
        if let Some(words) = words {
            s.push(text("found-for", "title", &format!("Titles with \"{}\"", isolate(&words))));
            s.push(list(
                "found",
                "",
                "server.profileAskedFound",
                json!({"account": id, "words": found}),
                "No title has that in its name.",
            ));
        }
        s.push(look_for(id, request));
        s.push(links("back", "", vec![go("asked", "What was asked for", "", &format!("profiles/{id}/asked"), "user")]));
        return Some(document("profile-asked-find", TITLE, "search", s));
    }
    let time: Option<TimeAsked> = get(backend, &ask.viewer, Read::TimeAsked(id.to_owned())).await.ok();
    if time.is_some_and(|t| t.given.is_none()) {
        let to = format!("profiles/{id}/time");
        s.push(links("time", "", vec![go("time", "More time today", "This was asked for as well", &to, "clock")]));
    }
    if all.requests.is_empty() {
        let words = format!("{} hasn't asked for a title today.", shown_name(&account));
        s.push(notice("none", "info", "Nothing to answer", &words));
    }
    // What waits comes first, then what is given, then the rest.
    for state in [Some(TitleRequestState::Waiting), Some(TitleRequestState::Yes), None] {
        let of = all.requests.iter().filter(|a| match &state {
            Some(state) => a.request.state == *state,
            None => !matches!(a.request.state, TitleRequestState::Waiting | TitleRequestState::Yes),
        });
        s.extend(of.map(|a| asked(a, &account)));
    }
    let about = "Everything this profile may do";
    let to = format!("profiles/{id}");
    s.push(links("more", "", vec![go("profile", "Limits and screen time", about, &to, "user")]));
    Some(document("profile-asked", TITLE, "user", s))
}

/// The rows of the page's lists: `words` is the request, with what was typed behind it.
pub(crate) async fn items(
    backend: &dyn Backend,
    ask: &Ask,
    kind: &str,
    account: &str,
    words: &str,
) -> Result<Vec<Item>, Fault> {
    let request = words.split_once('-').map_or(words, |(request, _)| request);
    match kind {
        "server.profileAskedFind" => {
            let mut words = field(&format!("asked-{request}"), "", "search", "");
            (words.max_length, words.required) = (40, true);
            Ok(vec![with_control(item("words", "Part of its name", ""), words)])
        }
        "server.profileAskedFound" => {
            let Some(typed) = words.split_once('-').and_then(|(_, words)| typed(words)) else { return Ok(Vec::new()) };
            let found: ItemPage = get(backend, &ask.viewer, Read::Find(typed)).await?;
            let shown = found.items.iter().filter(|t| can_choose(t.kind)).map(|t| {
                let m = AskedMatch {
                    id: t.id.clone(),
                    title: t.title.clone(),
                    kind: t.kind,
                    year: t.year,
                    rating: None,
                    only_today: t.kind == ItemKind::Show,
                };
                match_row(&m, account, request, false, false)
            });
            Ok(shown.collect())
        }
        _ => {
            let all: AskedTitles = get(backend, &ask.viewer, Read::TitlesAsked(account.to_owned())).await?;
            let one = all.requests.iter().find(|a| a.request.id == request);
            Ok(one
                .map(|a| {
                    let one = a.matches.len() == 1;
                    a.matches.iter().map(|m| match_row(m, account, request, true, one)).collect()
                })
                .unwrap_or_default())
        }
    }
}

/// What a profile sees where it asks: a form, and what came of what it asked for.
pub(crate) fn ask_for_one() -> Vec<Section> {
    let rows = list("ask-title-rows", "", "server.youAskTitle", json!({}), "");
    vec![
        heading("ask-title-heading", "Ask for a film, show or book"),
        text(
            "ask-title-about",
            "body",
            "Write what it's called. Whoever looks after this profile is told, and answers.",
        ),
        form("ask-title", "", "you.title.ask", "", "Ask", vec![rows]),
        list("asked-titles", "", "server.youAsked", json!({}), ""),
    ]
}

/// The rows of those two lists.
pub(crate) async fn own_items(backend: &dyn Backend, ask: &Ask, kind: &str) -> Result<Vec<Item>, Fault> {
    if kind == "server.youAskTitle" {
        let mut words = field("words", "", "text", "");
        (words.max_length, words.required) = (100, true);
        return Ok(vec![with_control(item("words", "What it's called", ""), words)]);
    }
    let all: TitleRequests = get(backend, &ask.viewer, Read::MyTitlesAsked).await?;
    let rows = all.requests.iter().map(|r| {
        let stands = match r.state {
            TitleRequestState::Waiting => "Waiting for an answer".to_owned(),
            TitleRequestState::Yes => format!("Yes, {}", how_long(r)),
            TitleRequestState::No => "Not now".to_owned(),
            _ => "Over".to_owned(),
        };
        let mut it = item(&format!("asked-{}", r.id), &isolate(&r.words), &stands);
        if let Some(id) = r.item_id.as_ref().filter(|_| r.state == TitleRequestState::Yes) {
            it.action = Some(witty_screens::Action::navigate(format!("/item/{id}")));
        }
        it
    });
    Ok(rows.collect())
}
