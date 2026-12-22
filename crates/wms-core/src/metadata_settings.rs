// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which metadata sources titles are looked up in: the switches of the built-in ones, and the owner's own agents.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::Error;

/// The most custom agents a server keeps.
pub const MAX_AGENTS: usize = 20;

/// Which name an anime is shown by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AnimeTitles {
    /// The English name, where there is one.
    #[default]
    English,
    /// The Japanese name in Latin letters.
    Romaji,
    /// The name in its own script.
    Native,
}

/// The switches of the built-in sources, as they are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Switches {
    tvmaze: bool,
    wikidata: bool,
    anime_titles: AnimeTitles,
}

impl Default for Switches {
    fn default() -> Self {
        Switches { tvmaze: true, wikidata: true, anime_titles: AnimeTitles::English }
    }
}

/// A custom agent as it is kept. The key in its header is only for the server's own requests.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct KeptAgent {
    id: String,
    name: String,
    url: String,
    #[serde(default)]
    header: String,
    kinds: Vec<String>,
    #[serde(default)]
    enabled: bool,
}

/// A custom agent, without the key in its header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetadataAgent {
    /// Its short id.
    pub id: String,
    /// Its name, for people.
    pub name: String,
    /// Its address, with `{title}`, `{year}` and `{type}` where those go.
    pub url: String,
    /// The name of the header its key is sent in, when it has one.
    pub header_name: Option<String>,
    /// The kinds of library it answers for.
    pub kinds: Vec<String>,
    /// Whether it is asked.
    pub enabled: bool,
}

/// Which sources titles are looked up in. Keys are apart: [`crate::MetadataKeys`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetadataSettings {
    /// Whether shows are looked up at TVmaze.
    pub tvmaze: bool,
    /// Whether films are looked up at Wikidata when there is no TMDB key.
    pub wikidata: bool,
    /// Which name an anime is shown by.
    pub anime_titles: AnimeTitles,
    /// The owner's own agents, in the order they are asked.
    pub agents: Vec<MetadataAgent>,
}

/// A custom agent to keep. The caller has checked its address, kinds and header: it knows how an agent is asked.
#[derive(Clone)]
pub struct MetadataAgentChange {
    /// See [`MetadataAgent::id`].
    pub id: String,
    /// See [`MetadataAgent::name`].
    pub name: String,
    /// See [`MetadataAgent::url`].
    pub url: String,
    /// `Name: value`, or empty for none. `None` leaves the one that is kept.
    pub header: Option<String>,
    /// See [`MetadataAgent::kinds`].
    pub kinds: Vec<String>,
    /// See [`MetadataAgent::enabled`].
    pub enabled: bool,
}

impl std::fmt::Debug for MetadataAgentChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MetadataAgentChange").field("id", &self.id).finish_non_exhaustive()
    }
}

/// Which sources to use from now on. What's `None` stays.
#[derive(Debug, Clone, Default)]
#[allow(missing_docs)]
pub struct MetadataSettingsChange {
    pub tvmaze: Option<bool>,
    pub wikidata: Option<bool>,
    pub anime_titles: Option<AnimeTitles>,
    /// The whole list, in the order they are asked.
    pub agents: Option<Vec<MetadataAgentChange>>,
}

/// Where an address leads: its scheme and server.
fn server_of(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let server = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    format!("{scheme}://{server}").to_lowercase()
}

/// The header to keep for an agent: the one given, or the one there is. A kept key never follows an agent to another
/// server: whoever moves it has to know the key.
fn header_for(at: usize, agent: &MetadataAgentChange, kept: &[KeptAgent]) -> Result<String, Error> {
    if let Some(given) = &agent.header {
        return Ok(given.trim().to_owned());
    }
    match kept.iter().find(|k| k.id == agent.id) {
        Some(was) if was.header.is_empty() || server_of(&was.url) == server_of(&agent.url) => Ok(was.header.clone()),
        Some(_) => Err(Error::invalid(
            format!("/metadata/agents/{at}/header"),
            "The address is on another server now. Type the key again, or leave it empty for none.",
        )),
        None => Ok(String::new()),
    }
}

/// The agents to keep, or what is wrong with them.
pub(crate) fn kept_agents(list: &[MetadataAgentChange], kept: &[KeptAgent]) -> Result<Vec<KeptAgent>, Error> {
    if list.len() > MAX_AGENTS {
        return Err(Error::invalid("/metadata/agents", format!("A server keeps at most {MAX_AGENTS} agents.")));
    }
    let mut ids = BTreeSet::new();
    let mut out = Vec::with_capacity(list.len());
    for (at, agent) in list.iter().enumerate() {
        if !ids.insert(agent.id.as_str()) {
            return Err(Error::invalid(format!("/metadata/agents/{at}/id"), "Two agents have the same id."));
        }
        out.push(KeptAgent {
            id: agent.id.clone(),
            name: agent.name.clone(),
            url: agent.url.clone(),
            header: header_for(at, agent, kept)?,
            kinds: agent.kinds.clone(),
            enabled: agent.enabled,
        });
    }
    Ok(out)
}

/// The header an agent would be kept with, to try it before it is kept.
pub(crate) fn header_to_try(agent: &MetadataAgentChange, kept: &[KeptAgent]) -> Result<String, Error> {
    header_for(0, agent, kept).map_err(|_| {
        Error::invalid("/agent/header", "The address is on another server now. Type the key again to try it.")
    })
}

impl Switches {
    pub(crate) fn changed(mut self, change: &MetadataSettingsChange) -> Switches {
        self.tvmaze = change.tvmaze.unwrap_or(self.tvmaze);
        self.wikidata = change.wikidata.unwrap_or(self.wikidata);
        self.anime_titles = change.anime_titles.unwrap_or(self.anime_titles);
        self
    }
}

impl MetadataSettings {
    pub(crate) fn of(switches: Switches, agents: Vec<KeptAgent>) -> MetadataSettings {
        let agents = agents
            .into_iter()
            .map(|a| MetadataAgent {
                header_name: a.header.split_once(':').map(|(name, _)| name.trim().to_owned()),
                id: a.id,
                name: a.name,
                url: a.url,
                kinds: a.kinds,
                enabled: a.enabled,
            })
            .collect();
        MetadataSettings {
            tvmaze: switches.tvmaze,
            wikidata: switches.wikidata,
            anime_titles: switches.anime_titles,
            agents,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(url: &str, header: Option<&str>) -> MetadataAgentChange {
        MetadataAgentChange {
            id: "club".into(),
            name: "Film club".into(),
            url: url.into(),
            header: header.map(Into::into),
            kinds: vec!["movies".into()],
            enabled: true,
        }
    }

    #[test]
    fn a_kept_key_stays_with_its_server() {
        let first = kept_agents(&[agent("http://club.lan/{title}", Some("X-Key: abc"))], &[]).expect("kept");
        assert_eq!(first[0].header, "X-Key: abc");
        let same = kept_agents(&[agent("http://CLUB.lan/v2?t={title}", None)], &first).expect("kept");
        assert_eq!(same[0].header, "X-Key: abc");
        for other in ["http://other.lan/{title}", "https://club.lan/{title}", "http://club.lan:81/{title}"] {
            assert!(kept_agents(&[agent(other, None)], &first).is_err(), "{other}");
            assert!(header_to_try(&agent(other, None), &first).is_err(), "{other}");
        }
        let none = kept_agents(&[agent("http://other.lan/{title}", Some(""))], &first).expect("kept");
        assert_eq!(none[0].header, "");
        let shown = MetadataSettings::of(Switches::default(), same);
        assert_eq!(shown.agents[0].header_name.as_deref(), Some("X-Key"));
        assert!(!format!("{shown:?}{:?}", agent("http://x/{title}", Some("X-Key: abc"))).contains("abc"));
    }
}
