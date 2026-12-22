// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Custom metadata agents: web services of the owner's own that are asked about titles.

use http::StatusCode;
use witty_client_api::{Invalid, types::*};
use wms_api::Problem;
use wms_metadata::{
    Config, Error, FetchError, Sources,
    agents::{Agent, parse_agents},
};

use super::*;
use crate::App;

/// How long trying an agent may take.
const LIMIT: std::time::Duration = std::time::Duration::from_secs(20);

/// The word a kind of library is kept as.
fn kind_word(kind: MetadataAgentKind) -> &'static str {
    match kind {
        MetadataAgentKind::Movies => "movies",
        MetadataAgentKind::Discs => "discs",
        MetadataAgentKind::Videos => "videos",
        MetadataAgentKind::Books => "books",
        MetadataAgentKind::Unknown => "",
    }
}

fn kind_of(word: &str) -> Option<MetadataAgentKind> {
    [MetadataAgentKind::Movies, MetadataAgentKind::Discs, MetadataAgentKind::Videos, MetadataAgentKind::Books]
        .into_iter()
        .find(|k| kind_word(*k) == word)
}

fn shown(agent: Agent) -> MetadataAgent {
    MetadataAgent {
        header_name: agent.header.split_once(':').map(|(name, _)| name.trim().to_owned()),
        kinds: agent.kinds.iter().filter_map(|k| kind_of(k)).collect(),
        id: agent.id,
        name: agent.name,
        url: agent.url,
        enabled: agent.enabled,
    }
}

/// The agent someone wrote, checked. `at` is where it is in the request. A key that isn't given again is the saved
/// one's, and only for the host it was given for: it is never sent anywhere else.
fn written(input: MetadataAgentInput, saved: &[Agent], at: &str) -> Result<Agent, Problem> {
    let before = saved.iter().find(|a| a.id == input.id);
    let mut agent = Agent {
        id: input.id,
        name: input.name,
        url: input.url,
        header: String::new(),
        kinds: input.kinds.into_iter().map(|k| kind_word(k).to_owned()).collect(),
        enabled: input.enabled,
    };
    match input.header {
        Some(header) => agent.header = text(header),
        None => {
            if let Some(before) = before.filter(|b| !b.header.is_empty()) {
                if before.host() != agent.host() {
                    let why = "The address is another host's now. Type the key for it, or take the key away.";
                    return Err(Invalid::new(&format!("{at}/header"), why).into());
                }
                agent.header.clone_from(&before.header);
            }
        }
    }
    agent.check().map_err(|(field, why)| Invalid::new(&format!("{at}/{field}"), why))?;
    Ok(agent)
}

impl App {
    async fn saved_agents(&self) -> Result<Vec<Agent>, Problem> {
        Ok(parse_agents(&self.core.metadata_agents().await.map_err(problem)?))
    }

    pub(super) async fn agents(&self) -> Result<MetadataAgentList, Problem> {
        Ok(MetadataAgentList { agents: self.saved_agents().await?.into_iter().map(shown).collect() })
    }

    pub(super) async fn save_agents(&self, body: MetadataAgentsInput) -> Result<MetadataAgentList, Problem> {
        let saved = self.saved_agents().await?;
        let mut agents: Vec<Agent> = Vec::with_capacity(body.agents.len());
        for (n, input) in body.agents.into_iter().enumerate() {
            let agent = written(input, &saved, &format!("/agents/{n}"))?;
            if agents.iter().any(|a| a.id == agent.id) {
                return Err(Invalid::new(&format!("/agents/{n}/id"), "Two agents have this ID.").into());
            }
            agents.push(agent);
        }
        let kept = serde_json::to_string(&agents).map_err(|e| Problem::internal(&e))?;
        self.core.set_metadata_agents(kept).await.map_err(problem)?;
        self.agents().await
    }

    pub(super) async fn try_agent(&self, body: MetadataAgentTest) -> Result<MetadataAgentFinding, Problem> {
        let title = body.title.trim();
        if title.is_empty() {
            return Err(Invalid::new("/title", "Type a title to look up.").into());
        }
        let agent = written(body.agent, &self.saved_agents().await?, "/agent")?;
        let kind = body.kind.map(kind_word).filter(|k| !k.is_empty()).unwrap_or(&agent.kinds[0]);
        let (fetch, _) = self.metadata_source()?;
        let sources = Sources::new(Config::default(), fetch);
        let failed = |why: String| {
            Problem::new(StatusCode::BAD_GATEWAY, "agent_failed", "The agent couldn't be asked").detail(why)
        };
        let nothing = || Problem::new(StatusCode::NOT_FOUND, "nothing_found", "The agent found nothing for that title");
        let found = match tokio::time::timeout(LIMIT, sources.try_agent(&agent, title, body.year, kind)).await {
            Ok(Ok(found)) => found,
            Ok(Err(Error::NotFound)) => return Err(nothing()),
            Err(_) | Ok(Err(Error::Fetch(FetchError::Timeout))) => {
                return Err(failed("It didn't answer in time.".into()));
            }
            Ok(Err(error)) => {
                // Whatever it says mustn't put the key on the screen.
                let key = agent.header.split_once(':').map(|(_, key)| key.trim()).unwrap_or_default();
                return Err(failed(wms_metadata::Secret::new(key).scrub(&error.to_string())));
            }
        };
        let filled = |s: String| (!s.is_empty()).then_some(s);
        Ok(MetadataAgentFinding {
            title: found.title,
            year: (found.year > 0).then_some(found.year),
            overview: filled(found.overview),
            tagline: filled(found.tagline),
            genres: found.genres,
            rating: (found.rating > 0.0).then_some(found.rating),
            content_rating: filled(found.content_rating),
            studio: filled(found.studio),
            runtime_minutes: (found.runtime_minutes > 0).then_some(found.runtime_minutes),
            picture: !found.poster.is_empty(),
        })
    }

    /// The saved agents as they would be sent back unchanged, for a page that changes one of them.
    pub(super) async fn agents_as_written(&self) -> Result<Vec<MetadataAgentInput>, Problem> {
        let agents = self.agents().await?.agents.into_iter();
        Ok(agents
            .map(|a| MetadataAgentInput {
                id: a.id,
                name: a.name,
                url: a.url,
                header: None,
                kinds: a.kinds,
                enabled: a.enabled,
            })
            .collect())
    }
}
