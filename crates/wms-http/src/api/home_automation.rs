// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Home automation: the address in the house that is called when playing starts, pauses, goes on and stops.

use witty_client_api::{Secret, types::*};
use wms_api::{Outcome, Problem, server::HomeAutomationApi};
use wms_notify::{Heard, HomeSetup, Played};

use super::notifications::{fail, service};
use crate::{App, Caller};

impl App {
    async fn home_automation(&self) -> Result<HomeAutomation, Problem> {
        let home = service(self)?.home();
        let (setup, last) = (home.setup().await.map_err(fail)?, home.last());
        Ok(HomeAutomation {
            on: setup.on,
            secret_set: !setup.secret.expose().is_empty(),
            url: setup.url,
            music: setup.music,
            last_at: last.and_then(|l| jiff::Timestamp::from_second(l.at).ok()).map(|t| t.to_string()),
            last_taken: last.map(|l| l.ok),
        })
    }

    /// Tells home automation what a player did.
    pub(super) fn player_did(&self, heard: Heard) {
        if let Some(notify) = &self.notify {
            notify.home().heard(heard);
        }
    }

    /// The same about something a module plays, when it began and each time its player says how it goes on.
    pub(super) fn module_play_goes(&self, session: i64, id: &str) {
        let Some(modules) = self.modules.as_ref() else { return };
        use wms_modules::host_api::PlayStartKind;
        let Some(now) = modules.now_playing().into_iter().find(|p| p.session == id) else { return };
        // A game isn't watched, and a book isn't played.
        let sound = match now.kind {
            PlayStartKind::Video => false,
            PlayStartKind::Music => true,
            _ => return,
        };
        let what = Played::Module { id: id.to_owned(), sound };
        self.player_did(Heard::Goes { session, what, paused: Some(now.paused) });
    }
}

impl HomeAutomationApi for App {
    async fn get_home_automation(&self, _: Caller) -> Outcome<HomeAutomation> {
        Ok(self.home_automation().await?.into())
    }

    async fn save_home_automation(&self, caller: Caller, body: HomeAutomationSave) -> Outcome<HomeAutomation> {
        if let Ok(sent) = serde_json::to_value(&body) {
            wms_log::redact::hold_secrets_in(&sent);
        }
        let on = body.on;
        let setup = HomeSetup {
            on,
            url: body.url,
            secret: body.secret.unwrap_or_else(|| Secret::new("")),
            music: body.music.unwrap_or(false),
        };
        service(self)?.home().set_up(setup).await.map_err(fail)?;
        tracing::info!(cat = "notify", by = %caller.viewer()?.account.name, on, "home automation was changed");
        Ok(self.home_automation().await?.into())
    }

    async fn forget_home_automation(&self, caller: Caller) -> Outcome<()> {
        service(self)?.home().forget().await.map_err(fail)?;
        tracing::info!(cat = "notify", by = %caller.viewer()?.account.name, "home automation was forgotten");
        Ok(().into())
    }

    async fn test_home_automation(&self, _: Caller) -> Outcome<()> {
        service(self)?.home().test().await.map_err(|e| match e {
            wms_notify::Error::Delivery(_) => {
                Problem::new(http::StatusCode::BAD_GATEWAY, "delivery_failed", "The address didn't take the call")
                    .detail("Check the address and the secret, and that the hub is on. It has to answer with success.")
            }
            other => fail(other),
        })?;
        Ok(().into())
    }
}
