// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Metadata providers.

use std::sync::Arc;

use witty_client_api::{Invalid, types::*};
use wms_api::{Outcome, Problem, server::ProvidersApi};
use wms_metadata::{Config, Error, Fetch, FetchError, HttpFetch, Secret, Sources, Urls};

use super::*;
use crate::{App, Caller};

/// How long a whole check may take.
const LIMIT: std::time::Duration = std::time::Duration::from_secs(20);
const NO_ANSWER: &str = "No answer from the service. Is this server online?";

fn words(error: &Error) -> String {
    match error {
        Error::Status { status: 401 | 403, .. } => "The key was not accepted. Check that you copied all of it.".into(),
        Error::Fetch(FetchError::Timeout) => NO_ANSWER.into(),
        other => other.to_string(),
    }
}

impl App {
    pub(super) fn metadata_source(&self) -> Result<(Arc<dyn Fetch>, Urls), Problem> {
        if let Some(p) = &self.metadata {
            return Ok((p.fetch.clone(), p.urls.clone()));
        }
        let agent = concat!("WittyMediaServer/", env!("CARGO_PKG_VERSION"));
        let fetch = HttpFetch::new(agent).map_err(|e| Problem::internal(&e))?;
        Ok((Arc::new(fetch), Urls::default()))
    }
}

impl ProvidersApi for App {
    async fn test_metadata_key(&self, _: Caller, body: ProviderKey) -> Outcome<ProviderCheck> {
        let key = Secret::new(text(body.key));
        if key.is_empty() {
            return Err(Invalid::new("/key", "Paste a key first.").into());
        }
        let pin = Secret::new(body.pin.map(text).unwrap_or_default());
        let (fetch, urls) = self.metadata_source()?;
        let mut config = Config { urls, ..Config::default() };
        match body.provider {
            MetadataProvider::Tmdb => config.tmdb_key = Some(key.clone()),
            MetadataProvider::Tvdb => config.tvdb = Some((key.clone(), pin.clone())),
            MetadataProvider::Unknown => return Err(Invalid::new("/provider", "Choose tmdb or tvdb.").into()),
        }
        let tmdb = config.tmdb_key.is_some();
        let sources = Sources::new(config, fetch);
        let check = async { if tmdb { sources.check_tmdb().await } else { sources.check_tvdb().await } };
        let error = match tokio::time::timeout(LIMIT, check).await {
            Ok(Ok(())) => None,
            // What a service sends back mustn't put the key on the screen.
            Ok(Err(error)) => Some(pin.scrub(&key.scrub(&words(&error)))),
            Err(_) => Some(NO_ANSWER.into()),
        };
        Ok(ProviderCheck { ok: error.is_none(), error }.into())
    }

    async fn list_metadata_agents(&self, _: Caller) -> Outcome<MetadataAgentList> {
        Ok(self.agents().await?.into())
    }

    async fn set_metadata_agents(&self, _: Caller, body: MetadataAgentsInput) -> Outcome<MetadataAgentList> {
        Ok(self.save_agents(body).await?.into())
    }

    async fn test_metadata_agent(&self, _: Caller, body: MetadataAgentTest) -> Outcome<MetadataAgentFinding> {
        Ok(self.try_agent(body).await?.into())
    }
}
