// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The handlers: the contract's words on one side, the rules on the other. Nothing is decided here.

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use witty_client_api::{Secret, types::*};
use wms_api::{
    Outcome, Problem,
    server::{AccountsApi, ItemsApi, LibrariesApi, PlaybackApi, ScreensApi, ServerApi},
};
use wms_core as core;

use crate::{App, Caller};

/// An error from the rules, as the contract says it.
pub(crate) fn problem(error: core::Error) -> Problem {
    let words = error.to_string();
    match error {
        core::Error::NotFound => Problem::not_found(),
        core::Error::WrongPassword => {
            Problem::new(StatusCode::FORBIDDEN, "wrong_password", "Wrong name or password").detail(words)
        }
        core::Error::SetupCode => Problem::new(StatusCode::FORBIDDEN, "setup_code", "The setup code is needed")
            .detail(words)
            .field("/setupCode"),
        core::Error::TooManyTries { wait } => {
            Problem::new(StatusCode::TOO_MANY_REQUESTS, "too_many_tries", "Too many tries")
                .detail(words)
                .retry_after(wait)
        }
        core::Error::Conflict(_) => {
            Problem::new(StatusCode::CONFLICT, "conflict", "That can't be done now").detail(words)
        }
        core::Error::Invalid { field, .. } => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right").detail(words).field(field)
        }
        core::Error::Database(_) | core::Error::Crypto(_) => Problem::internal(&words),
    }
}

/// An id from an address. One that isn't a number leads nowhere, like one nobody has.
fn number(id: &str) -> Result<i64, Problem> {
    id.parse().map_err(|_| Problem::not_found())
}

fn when(seconds: i64) -> String {
    let time = OffsetDateTime::from_unix_timestamp(seconds).unwrap_or(OffsetDateTime::UNIX_EPOCH);
    time.format(&Rfc3339).unwrap_or_default()
}

fn account(a: core::Account) -> Account {
    let role = match a.role {
        core::Role::Admin => Role::Admin,
        core::Role::Adult => Role::Adult,
        core::Role::Kids => Role::Kids,
        core::Role::Guest => Role::Guest,
    };
    Account { id: a.id.to_string(), name: a.name, role, created_at: when(a.created_at) }
}

fn signed_in(s: core::SignedIn) -> SignedIn {
    SignedIn { token: s.token.into(), account: account(s.account) }
}

fn library(l: core::Library) -> Library {
    let kind = match l.kind {
        core::LibraryKind::Movies => LibraryKind::Movies,
        core::LibraryKind::Shows => LibraryKind::Shows,
        core::LibraryKind::Music => LibraryKind::Music,
        core::LibraryKind::Videos => LibraryKind::Videos,
    };
    let folders = (!l.folders.is_empty()).then_some(l.folders);
    Library { id: l.id.to_string(), name: l.name, kind, folders, created_at: when(l.created_at) }
}

fn draft(l: LibraryInput) -> Result<core::LibraryDraft, Problem> {
    let kind = match l.kind {
        LibraryKind::Movies => core::LibraryKind::Movies,
        LibraryKind::Shows => core::LibraryKind::Shows,
        LibraryKind::Music => core::LibraryKind::Music,
        LibraryKind::Videos => core::LibraryKind::Videos,
        // The contract's checks have refused it already.
        LibraryKind::Unknown => return Err(Problem::not_found()),
    };
    Ok(core::LibraryDraft { name: l.name, kind, folders: l.folders })
}

fn text(secret: Secret) -> String {
    secret.expose().to_owned()
}

impl ServerApi for App {
    async fn get_health(&self, _: Caller) -> Outcome<Health> {
        Ok(Health { ok: true, instance: self.instance.clone() }.into())
    }

    async fn get_server(&self, caller: Caller) -> Outcome<ServerInfo> {
        let info = ServerInfo {
            product: "WittyMediaServer".into(),
            name: self.core.server_name().await.map_err(problem)?,
            id: self.core.server_id().into(),
            api: CONTRACT_VERSION.into(),
            version: caller.viewer.map(|_| env!("CARGO_PKG_VERSION").into()),
            setup_required: self.core.setup_required().await.map_err(problem)?,
        };
        Ok(info.into())
    }

    async fn get_contract(&self, _: Caller) -> Outcome<Response> {
        let json = [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))];
        Ok((json, wms_api::CONTRACT).into_response().into())
    }
}

impl AccountsApi for App {
    async fn create_first_account(&self, caller: Caller, body: FirstAccount) -> Outcome<SignedIn> {
        let code = body.setup_code.unwrap_or_default();
        let code = (!caller.origin.here).then_some(code.as_str());
        let password = text(body.password);
        let made = self.core.create_first_account(&body.name, password, body.device, code, caller.origin.address);
        Ok(signed_in(made.await.map_err(problem)?).into())
    }

    async fn list_sessions(&self, caller: Caller) -> Outcome<SessionList> {
        let viewer = caller.viewer()?;
        let sessions = self.core.sessions(viewer).await.map_err(problem)?.into_iter().map(|s| Session {
            current: s.id == viewer.session,
            id: s.id.to_string(),
            device: s.device,
            created_at: when(s.created_at),
            last_seen_at: when(s.last_seen_at),
        });
        Ok(SessionList { sessions: sessions.collect() }.into())
    }

    async fn create_session(&self, caller: Caller, body: Credentials) -> Outcome<SignedIn> {
        let made = self.core.sign_in(&body.name, text(body.password), body.device, caller.origin.address);
        Ok(signed_in(made.await.map_err(problem)?).into())
    }

    async fn delete_session(&self, caller: Caller, session_id: String) -> Outcome<()> {
        let viewer = caller.viewer()?;
        let session = if session_id == "current" { viewer.session } else { number(&session_id)? };
        self.core.sign_out(viewer, session).await.map_err(problem)?;
        Ok(().into())
    }

    async fn get_me(&self, caller: Caller) -> Outcome<Account> {
        Ok(account(caller.viewer()?.account.clone()).into())
    }

    async fn change_my_password(&self, caller: Caller, body: PasswordChange) -> Outcome<()> {
        let (current, new) = (text(body.current), text(body.new));
        let viewer = caller.viewer()?;
        self.core.change_password(viewer, current, new, caller.origin.address).await.map_err(problem)?;
        Ok(().into())
    }

    async fn list_accounts(&self, _: Caller) -> Outcome<AccountList> {
        let accounts = self.core.accounts().await.map_err(problem)?;
        Ok(AccountList { accounts: accounts.into_iter().map(account).collect() }.into())
    }

    async fn create_account(&self, _: Caller, body: NewAccount) -> Outcome<Account> {
        let role = match body.role {
            Role::Admin => core::Role::Admin,
            Role::Adult => core::Role::Adult,
            Role::Kids => core::Role::Kids,
            // The contract's checks have refused `Unknown` already. If that ever changed, it gets the least.
            Role::Guest | Role::Unknown => core::Role::Guest,
        };
        let made = self.core.create_account(&body.name, role, text(body.password)).await.map_err(problem)?;
        Ok(account(made).into())
    }

    async fn delete_account(&self, _: Caller, account_id: String) -> Outcome<()> {
        self.core.delete_account(number(&account_id)?).await.map_err(problem)?;
        Ok(().into())
    }
}

impl LibrariesApi for App {
    async fn list_libraries(&self, caller: Caller) -> Outcome<LibraryList> {
        let libraries = self.core.libraries(caller.viewer()?).await.map_err(problem)?;
        Ok(LibraryList { libraries: libraries.into_iter().map(library).collect() }.into())
    }

    async fn create_library(&self, _: Caller, body: LibraryInput) -> Outcome<Library> {
        Ok(library(self.core.create_library(draft(body)?).await.map_err(problem)?).into())
    }

    async fn get_library(&self, caller: Caller, library_id: String) -> Outcome<Library> {
        let found = self.core.library(caller.viewer()?, number(&library_id)?).await;
        Ok(library(found.map_err(problem)?).into())
    }

    async fn update_library(&self, _: Caller, library_id: String, body: LibraryInput) -> Outcome<Library> {
        let changed = self.core.update_library(number(&library_id)?, draft(body)?).await;
        Ok(library(changed.map_err(problem)?).into())
    }

    async fn delete_library(&self, _: Caller, library_id: String) -> Outcome<()> {
        self.core.delete_library(number(&library_id)?).await.map_err(problem)?;
        Ok(().into())
    }
}

impl ItemsApi for App {}

impl PlaybackApi for App {}

impl ScreensApi for App {}
