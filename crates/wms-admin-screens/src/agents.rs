// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Custom metadata agents: the owner's own web services that are asked about titles before the built-in ones.

use serde_json::json;
use witty_client_api::types::{MetadataAgent, MetadataAgentList};
use witty_screens::{Item, Page, Props, PropsExt};
use wms_screens::Ask;
use wms_words::isolate;

use crate::{
    Fault, Listing,
    backend::{Backend, Read, get},
    fault_page,
    parts::*,
};

const TITLE: &str = "Custom agents";
const ICON: &str = "globe";
const MISSING: &str = "Titles aren't looked up on this server.";

/// The kinds of library an agent can be asked for.
const KINDS: [(&str, &str); 4] = [("movies", "Movies"), ("discs", "Discs"), ("videos", "Videos"), ("books", "Books")];

/// The list, one agent's page, or the page that adds one (`new`).
pub(crate) async fn page(backend: &dyn Backend, ask: &Ask, which: Option<&str>) -> Option<Page> {
    let list: MetadataAgentList = match get(backend, &ask.viewer, Read::Agents).await {
        Ok(list) => list,
        Err(fault) => return Some(fault_page("admin-agents", TITLE, ICON, &fault, MISSING)),
    };
    match which {
        None => Some(index(&list)),
        Some("new") => Some(document("admin-agent-new", "Add an agent", ICON, one(None))),
        Some(id) => {
            let at = list.agents.iter().position(|a| a.id == id)?;
            let agent = &list.agents[at];
            let mut s = one(Some(agent));
            let mut tools = Vec::new();
            if at > 0 {
                tools.push(button(
                    "first",
                    "Ask this one first",
                    "admin.agents.first",
                    json!({"id": id}),
                    "",
                    "secondary",
                ));
            }
            tools.push(button(
                "remove",
                "Remove it",
                "admin.agents.remove",
                json!({"id": id}),
                "Remove this agent? What it already told about your titles stays.",
                "danger",
            ));
            s.extend([
                form(
                    "try",
                    "Try it",
                    "admin.agents.test",
                    id,
                    "Look it up",
                    vec![list_of("try-rows", "server.agentTry", id)],
                ),
                row("tools", tools),
            ]);
            Some(document("admin-agent", &isolate(&agent.name), ICON, s))
        }
    }
}

fn list_of(id: &str, kind: &str, agent: &str) -> witty_screens::Section {
    list(id, "", kind, json!({"agent": agent}), "")
}

fn index(list: &MetadataAgentList) -> Page {
    let mut s = vec![text(
        "about",
        "body",
        "A custom agent is a web address that answers with JSON: a club's movie list, a family archive or a script of your own. Agents are asked before the built-in services, and only fill in what's still empty.",
    )];
    if list.agents.is_empty() {
        s.push(text("none", "body", "No custom agents yet."));
    } else {
        let rows = list.agents.iter().map(|a| {
            let kinds: Vec<&str> =
                KINDS.iter().filter(|(k, _)| a.kinds.iter().any(|x| word(x) == *k)).map(|(_, l)| *l).collect();
            let kinds = kinds.join(", ");
            let about = if a.enabled { kinds } else { format!("Off · {kinds}") };
            go(&format!("agent-{}", a.id), &isolate(&a.name), &about, &format!("admin/agents/{}", a.id), ICON)
        });
        s.push(links("agents", "In the order they're asked", rows.collect()));
    }
    let mut last = Vec::new();
    if list.agents.len() < 20 {
        last.push(go("add", "Add an agent", "", "admin/agents/new", "plus"));
    }
    last.push(go("metadata", "Titles and artwork", "", "admin/settings/metadata", "movie"));
    s.push(links("more", "", last));
    document("admin-agents", TITLE, ICON, s)
}

/// The form of one agent, or of a new one.
fn one(agent: Option<&MetadataAgent>) -> Vec<witty_screens::Section> {
    let id = agent.map_or("", |a| a.id.as_str());
    vec![
        text(
            "about",
            "body",
            "The address is asked with {title}, {year} and {type} filled in. It answers with title, year, overview, tagline, genres, rating, contentRating, studio, runtimeMinutes, poster and backdrop, as far as it knows them.",
        ),
        form("agent", "", "admin.agents.save", id, "Save", vec![list_of("agent-rows", "server.agent", id)]),
    ]
}

/// The rows of an agent's forms.
pub(crate) async fn items(backend: &dyn Backend, ask: &Ask, kind: &str, source: &Props) -> Result<Listing, Fault> {
    if kind == "server.agentTry" {
        return Ok(vec![
            with_control(item("title", "Title", ""), field("title", "", "text", "")),
            with_control(item("year", "Year", "Leave it empty when you don't know it"), field("year", "", "text", "")),
        ]
        .into());
    }
    let list: MetadataAgentList = get(backend, &ask.viewer, Read::Agents).await?;
    let id = source.text("agent");
    let agent = list.agents.iter().find(|a| a.id == id);
    let mut rows: Vec<Item> = vec![
        with_control(item("name", "Name", ""), field("name", agent.map_or("", |a| &a.name), "text", "Movie club")),
        with_control(
            item("url", "Address", ""),
            field(
                "url",
                agent.map_or("", |a| &a.url),
                "text",
                "http://films.example.com/find?title={title}&year={year}",
            ),
        ),
        with_control(item("enabled", "Ask it", ""), switch("enabled", agent.is_none_or(|a| a.enabled))),
    ];
    rows.extend(KINDS.iter().map(|(kind, label)| {
        let name = format!("kind-{kind}");
        let on = agent.map_or(*kind == "movies", |a| a.kinds.iter().any(|k| word(k) == *kind));
        with_control(item(&name, label, "Ask it about titles in these libraries"), switch(&name, on))
    }));
    let kept = agent.and_then(|a| a.header_name.as_deref());
    rows.push(with_control(
        item(
            "header",
            "Key",
            &match kept {
                Some(name) => format!("A key is sent as {}. Type a new one to change it.", isolate(name)),
                None => "Only if it needs one: the header to send, such as X-Key: value".to_owned(),
            },
        ),
        password("header", kept.is_some(), ""),
    ));
    if kept.is_some() {
        rows.push(with_control(item("clearHeader", "Forget the key", ""), switch("clearHeader", false)));
    }
    Ok(rows.into())
}
