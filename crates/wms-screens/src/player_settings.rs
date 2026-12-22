// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A profile's player and music settings: WittyScreens' Settings, checked by its own check before the core keeps
//! them, so every app reads the same values.

use serde_json::{Map, Value};
use witty_screens as ws;
use wms_core::Viewer;

use crate::looks::failed;
use crate::{Error, Screens};

/// The longest settings kept, in bytes of JSON.
const MOST: usize = 4 << 10;

impl Screens {
    /// This person's settings, with the default for everything they haven't changed.
    pub async fn player_settings(&self, viewer: &Viewer) -> Result<ws::Settings, Error> {
        let kept = self.0.core.player_settings(viewer).await?;
        // What no longer reads (the SDK changed) is as good as nothing; what's no longer a choice is the default.
        let mut settings: ws::Settings = kept.and_then(|k| serde_json::from_str(&k).ok()).unwrap_or_default();
        settings.clamp();
        Ok(settings)
    }

    /// Replaces this person's settings. What's left out is the default.
    pub async fn set_player_settings(&self, viewer: &Viewer, sent: Map<String, Value>) -> Result<(), Error> {
        let wrong = |path: &str, message: String| Error::Invalid(vec![(path.into(), message)]);
        let settings: ws::Settings = serde_json::from_value(Value::Object(sent))
            .map_err(|e| wrong("/", format!("isn't player settings: {e}")))?;
        let refused: Vec<(String, String)> = settings
            .validate()
            .into_iter()
            .filter(|i| matches!(i.severity, ws::Severity::Error))
            .map(|i| (i.path, i.message))
            .collect();
        if !refused.is_empty() {
            return Err(Error::Invalid(refused));
        }
        let json = serde_json::to_string(&settings).map_err(failed)?;
        if json.len() > MOST {
            return Err(wrong("/", "is too long".into()));
        }
        Ok(self.0.core.keep_player_settings(viewer, Some(json)).await?)
    }
}
