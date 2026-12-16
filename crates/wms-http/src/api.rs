// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The handlers: the contract's words on one side, the rules on the other. Nothing is decided here.

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use witty_client_api::{Invalid, Secret, types::*};
use wms_api::{
    Outcome, Problem,
    server::{AccountsApi, ItemsApi, LibrariesApi, PlaybackApi, ScreensApi, ServerApi, SettingsApi, TasksApi},
};
use wms_core as core;

use crate::{App, Caller, events};

/// An error from the rules, as the contract says it.
pub(crate) fn problem(error: core::Error) -> Problem {
    let words = error.to_string();
    match error {
        core::Error::NotFound => Problem::not_found(),
        core::Error::WrongPassword => {
            Problem::new(StatusCode::FORBIDDEN, "wrong_password", "Wrong name or password").detail(words)
        }
        core::Error::PinNeeded => Problem::new(StatusCode::FORBIDDEN, "parents_pin", "The parents' PIN is needed")
            .detail(words)
            .field("/parentsPin"),
        core::Error::WrongPin => Problem::new(StatusCode::FORBIDDEN, "wrong_pin", "That isn't the parents' PIN")
            .detail(words)
            .field("/parentsPin"),
        core::Error::CodeNeeded => Problem::new(StatusCode::UNAUTHORIZED, "code_needed", "A two-factor code is needed")
            .detail(words)
            .field("/code"),
        core::Error::CodeWrong => {
            Problem::new(StatusCode::FORBIDDEN, "code_wrong", "That code isn't right").detail(words).field("/code")
        }
        core::Error::ConfirmNeeded => {
            Problem::new(StatusCode::FORBIDDEN, "confirm_needed", "Your password is needed again").detail(words)
        }
        core::Error::SetupCode => Problem::new(StatusCode::FORBIDDEN, "setup_code", "The setup code is needed")
            .detail(words)
            .field("/setupCode"),
        core::Error::TooManyTries { wait } => {
            Problem::new(StatusCode::TOO_MANY_REQUESTS, "too_many_tries", "Too many tries")
                .detail(words)
                .retry_after(wait)
        }
        core::Error::NotAllowed(_) => {
            Problem::new(StatusCode::FORBIDDEN, "not_allowed", "That isn't allowed").detail(words)
        }
        core::Error::Conflict(_) => {
            Problem::new(StatusCode::CONFLICT, "conflict", "That can't be done now").detail(words)
        }
        core::Error::Invalid { field, .. } => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right").detail(words).field(field)
        }
        core::Error::Database(_) | core::Error::Crypto(_) | core::Error::Kept(_) => Problem::internal(&words),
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

fn role(r: core::Role) -> Role {
    match r {
        core::Role::Admin => Role::Admin,
        core::Role::Adult => Role::Adult,
        core::Role::Kids => Role::Kids,
        core::Role::Guest => Role::Guest,
    }
}

/// A picture, from how it's kept. One that can't be read shows the first letter.
fn picture(kept: Option<&str>) -> Option<Picture> {
    let (shape, colour) = kept?.split_once(':')?;
    let word = |w: &str| serde_json::Value::String(w.into());
    Some(Picture {
        shape: serde_json::from_value(word(shape)).ok()?,
        colour: serde_json::from_value(word(colour)).ok()?,
    })
}

/// A picture, as it's kept. The contract's checks have made sure both words are known.
fn kept_picture(p: Option<Picture>) -> Result<Option<String>, Problem> {
    let Some(p) = p else { return Ok(None) };
    let word = |v: serde_json::Result<serde_json::Value>| match v {
        Ok(serde_json::Value::String(w)) => Ok(w),
        _ => Err(Problem::internal(&"a picture's words")),
    };
    Ok(Some(format!("{}:{}", word(serde_json::to_value(p.shape))?, word(serde_json::to_value(p.colour))?)))
}

fn account(a: core::Account) -> Account {
    Account {
        id: a.id.to_string(),
        picture: picture(a.picture.as_deref()),
        name: a.name,
        display_name: a.display_name,
        role: role(a.role),
        has_password: a.has_password,
        two_factor: a.two_factor,
        created_at: when(a.created_at),
    }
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

fn shown_limits(l: core::Limits) -> Limits {
    let ages = |a: core::AgeLimit| AgeLimit { age: a.age.into(), unrated: a.unrated };
    Limits {
        ages: l.ages.map(ages),
        music_ages: l.music_ages.map(ages),
        library_ids: l.libraries.map(|ids| ids.iter().map(i64::to_string).collect()),
        only_genres: l.only_genres,
        blocked_genres: (!l.blocked_genres.is_empty()).then_some(l.blocked_genres),
        kept_on_device: l.kept_on_device.then_some(true),
    }
}

fn asked_limits(l: Limits) -> Result<core::Limits, Problem> {
    let ages = |a: AgeLimit| -> Result<core::AgeLimit, Problem> {
        // The contract's checks have made sure it fits.
        let age = u8::try_from(a.age).map_err(|e| Problem::internal(&e))?;
        Ok(core::AgeLimit { age, unrated: a.unrated })
    };
    let libraries = l.library_ids.map(|ids| {
        let ids = ids.iter().enumerate().map(|(i, id)| {
            let wrong = |_| Problem::from(Invalid::new(&format!("/libraryIds/{i}"), "isn't a library's id"));
            id.parse().map_err(wrong)
        });
        ids.collect::<Result<_, _>>()
    });
    Ok(core::Limits {
        ages: l.ages.map(ages).transpose()?,
        music_ages: l.music_ages.map(ages).transpose()?,
        libraries: libraries.transpose()?,
        only_genres: l.only_genres,
        blocked_genres: l.blocked_genres.unwrap_or_default(),
        kept_on_device: l.kept_on_device.unwrap_or(false),
    })
}

fn settings(s: core::Settings) -> Settings {
    let sign_in_screen = match s.sign_in_screen {
        core::SignInScreen::Profiles => SignInScreen::Profiles,
        core::SignInScreen::Names => SignInScreen::Names,
    };
    Settings {
        name_colouring: s.name_colouring,
        name_spans: s.name_spans.into_iter().map(span).collect(),
        name_mark: NameMark { kind: mark_kind(s.name_mark.kind), text: s.name_mark.text },
        server_name: s.server_name,
        adults_manage_kids: s.adults_manage_kids,
        sign_in_screen,
        profiles_away: s.profiles_away,
        parents_pin_set: s.parents_pin_set,
    }
}

pub(crate) fn task(t: core::Task) -> Task {
    let state = match t.state {
        core::TaskState::Running => TaskState::Running,
        core::TaskState::Done => TaskState::Done,
        core::TaskState::Failed => TaskState::Failed,
        core::TaskState::Cancelled => TaskState::Cancelled,
        core::TaskState::Interrupted => TaskState::Interrupted,
    };
    Task {
        id: t.id.to_string(),
        kind: t.kind,
        title: t.title,
        state,
        percent: t.percent.map(Into::into),
        detail: t.detail,
        started_at: when(t.started_at),
        ended_at: t.ended_at.map(when),
    }
}

fn text(secret: Secret) -> String {
    secret.expose().to_owned()
}

impl ServerApi for App {
    async fn get_health(&self, _: Caller) -> Outcome<Health> {
        Ok(Health { ok: true, instance: self.instance.clone() }.into())
    }

    async fn get_server(&self, caller: Caller) -> Outcome<ServerInfo> {
        let settings = self.core.settings().await.map_err(problem)?;
        let info = ServerInfo {
            product: "WittyMediaServer".into(),
            name_parts: settings.name_parts().into_iter().map(name_part).collect(),
            mark: NameBadge {
                kind: mark_kind(settings.name_mark.kind),
                shown: settings.name_mark.shown(&settings.server_name),
            },
            name: settings.server_name,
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

    async fn stream_events(&self, caller: Caller) -> Outcome<Response> {
        let events = self.core.events(caller.viewer()?, caller.last_event.as_deref()).map_err(problem)?;
        Ok(events::answer(events).into())
    }

    async fn get_network(&self, _: Caller) -> Outcome<Network> {
        Ok(self.network_now().into())
    }

    async fn change_port(&self, _: Caller, body: PortChange) -> Outcome<Network> {
        // The contract has kept it from 1 to 65535.
        self.network.choose(u16::try_from(body.port).unwrap_or(0))?;
        Ok(self.network_now().into())
    }

    async fn restart_server(&self, caller: Caller) -> Outcome<()> {
        tracing::warn!(by = caller.viewer()?.account.id, "the server is restarting, as an administrator asked");
        self.network.ask_restart();
        Ok(().into())
    }
}

impl App {
    fn network_now(&self) -> Network {
        let (port, set_by, next) = self.network.now();
        let set_by = match set_by {
            wms_config::SetBy::Default => PortSetBy::Default,
            wms_config::SetBy::File => PortSetBy::File,
            wms_config::SetBy::Command => PortSetBy::Command,
        };
        Network { port: port.into(), set_by, next_port: next.into() }
    }
}

fn colour(c: core::Colour) -> NameColour {
    let plain = |kind| NameColour { kind, token: None, hex: None, stops: None, angle: None };
    match c {
        core::Colour::Fg => plain(NameColourKind::Fg),
        core::Colour::Accent => plain(NameColourKind::Accent),
        core::Colour::Token { token } => NameColour { token: Some(token), ..plain(NameColourKind::Token) },
        core::Colour::Static { hex } => NameColour { hex: Some(hex), ..plain(NameColourKind::Static) },
        core::Colour::Gradient { stops, angle } => {
            NameColour { stops: Some(stops), angle: Some(angle.into()), ..plain(NameColourKind::Gradient) }
        }
    }
}

/// What's missing is refused by the rules, which say what a colour of its kind needs.
fn colour_of(c: NameColour) -> core::Colour {
    match c.kind {
        NameColourKind::Accent => core::Colour::Accent,
        NameColourKind::Token => core::Colour::Token { token: c.token.unwrap_or_default() },
        NameColourKind::Static => core::Colour::Static { hex: c.hex.unwrap_or_default() },
        NameColourKind::Gradient => core::Colour::Gradient {
            stops: c.stops.unwrap_or_default(),
            angle: u16::try_from(c.angle.unwrap_or(90)).unwrap_or(90),
        },
        NameColourKind::Fg | NameColourKind::Unknown => core::Colour::Fg,
    }
}

fn name_part(p: core::Part) -> NamePart {
    NamePart { text: p.text, color: colour(p.color), bold: p.bold.then_some(true) }
}

fn span(s: core::Span) -> NameSpan {
    let at = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
    NameSpan { from: at(s.from), to: at(s.to), color: colour(s.color), bold: s.bold.then_some(true) }
}

fn span_of(s: NameSpan) -> core::Span {
    // The contract has kept them from 0 to 80.
    let at = |n: i32| usize::try_from(n).unwrap_or(0);
    core::Span { from: at(s.from), to: at(s.to), color: colour_of(s.color), bold: s.bold.unwrap_or(false) }
}

fn mark_kind(k: core::MarkKind) -> NameMarkKind {
    match k {
        core::MarkKind::Letter => NameMarkKind::Letter,
        core::MarkKind::Initials => NameMarkKind::Initials,
        core::MarkKind::Text => NameMarkKind::Text,
        core::MarkKind::Image => NameMarkKind::Image,
    }
}

fn mark_of(m: NameMark) -> core::Mark {
    let kind = match m.kind {
        NameMarkKind::Initials => core::MarkKind::Initials,
        NameMarkKind::Text => core::MarkKind::Text,
        NameMarkKind::Image => core::MarkKind::Image,
        NameMarkKind::Letter | NameMarkKind::Unknown => core::MarkKind::Letter,
    };
    core::Mark { kind, text: m.text }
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
        let made = self.core.sign_in(&body.name, body.password.map(text), body.code, body.device, caller.origin);
        Ok(signed_in(made.await.map_err(problem)?).into())
    }

    async fn switch_profile(&self, caller: Caller, body: ProfileSwitch) -> Outcome<SignedIn> {
        let to = core::Switch {
            name: body.name,
            password: body.password.map(text),
            code: body.code,
            device: body.device,
            pin: body.parents_pin.map(text),
        };
        let switched = self.core.switch_profile(caller.viewer()?, to, caller.origin);
        Ok(signed_in(switched.await.map_err(problem)?).into())
    }

    async fn list_profiles(&self, caller: Caller) -> Outcome<ProfileList> {
        let home = caller.origin.home;
        let (shown, accounts) = self.core.profiles(caller.origin).await.map_err(problem)?;
        let profiles = accounts.into_iter().map(|a| Profile {
            id: a.id.to_string(),
            picture: picture(a.picture.as_deref()),
            name: a.name,
            display_name: a.display_name,
            role: role(a.role),
            // Away from home nobody needs to know which accounts have none.
            needs_password: a.has_password || !home,
        });
        Ok(ProfileList { shown, profiles: profiles.collect() }.into())
    }

    async fn set_my_picture(&self, caller: Caller, body: PictureChoice) -> Outcome<Account> {
        let chosen = self.core.set_my_picture(caller.viewer()?, kept_picture(body.picture)?).await;
        Ok(account(chosen.map_err(problem)?).into())
    }

    async fn remove_password(&self, caller: Caller, account_id: String) -> Outcome<()> {
        self.core.remove_password(caller.viewer()?, number(&account_id)?).await.map_err(problem)?;
        Ok(().into())
    }

    async fn keep_in_browser(&self, caller: Caller) -> Outcome<Response> {
        let (Some(token), Some(page)) = (&caller.token, &caller.page) else {
            let words = "Only this server's own web page can do this, right after signing in. A proxy in front of the server has to \
                         pass the Host header on.";
            return Err(Problem::new(StatusCode::FORBIDDEN, "not_our_page", "That can't be done here").detail(words));
        };
        // The session decides how long it lasts. 400 days is the longest a browser keeps a cookie.
        let cookie = format!(
            "{}={}; Path=/; Max-Age=34560000; HttpOnly; SameSite=Strict{}",
            crate::cookie_name(self.core.server_id()),
            token.expose(),
            if page.starts_with("https:") { "; Secure" } else { "" },
        );
        let mut cookie = HeaderValue::try_from(cookie).map_err(|e| Problem::internal(&e))?;
        cookie.set_sensitive(true);
        Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response().into())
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

    async fn list_accounts(&self, caller: Caller) -> Outcome<AccountList> {
        let accounts = self.core.accounts(caller.viewer()?).await.map_err(problem)?;
        Ok(AccountList { accounts: accounts.into_iter().map(account).collect() }.into())
    }

    async fn create_account(&self, caller: Caller, body: NewAccount) -> Outcome<Account> {
        let role = match body.role {
            Role::Admin => core::Role::Admin,
            Role::Adult => core::Role::Adult,
            Role::Kids => core::Role::Kids,
            // The contract's checks have refused `Unknown` already. If that ever changed, it gets the least.
            Role::Guest | Role::Unknown => core::Role::Guest,
        };
        let (password, picture) = (body.password.map(text), kept_picture(body.picture)?);
        let made = self.core.create_account(caller.viewer()?, &body.name, role, password, picture);
        let made = made.await.map_err(problem)?;
        Ok(account(made).into())
    }

    async fn delete_account(&self, caller: Caller, account_id: String) -> Outcome<()> {
        self.core.delete_account(caller.viewer()?, number(&account_id)?).await.map_err(problem)?;
        Ok(().into())
    }

    async fn update_account(&self, caller: Caller, account_id: String, body: AccountInput) -> Outcome<Account> {
        let id = number(&account_id)?;
        let picture = kept_picture(body.picture)?;
        let changed = self.core.update_account(caller.viewer()?, id, &body.name, body.display_name, picture).await;
        Ok(account(changed.map_err(problem)?).into())
    }

    async fn reset_password(&self, caller: Caller, account_id: String, body: PasswordReset) -> Outcome<()> {
        let reset = self.core.reset_password(caller.viewer()?, number(&account_id)?, text(body.password));
        reset.await.map_err(problem)?;
        Ok(().into())
    }

    async fn confirm_me(&self, caller: Caller, body: Confirmation) -> Outcome<()> {
        let confirmed = self.core.confirm(caller.viewer()?, text(body.password), body.code, caller.origin.address);
        confirmed.await.map_err(problem)?;
        Ok(().into())
    }

    async fn get_two_factor(&self, caller: Caller) -> Outcome<TwoFactor> {
        let t = self.core.two_factor(caller.viewer()?).await.map_err(problem)?;
        let recovery_left = i32::try_from(t.recovery_left).unwrap_or(i32::MAX);
        Ok(TwoFactor { on: t.on, recovery_left, available: t.available }.into())
    }

    async fn start_two_factor(&self, caller: Caller) -> Outcome<TwoFactorSetup> {
        let setup = self.core.start_two_factor(caller.viewer()?).await.map_err(problem)?;
        Ok(TwoFactorSetup { secret: setup.secret, uri: setup.uri }.into())
    }

    async fn turn_on_two_factor(&self, caller: Caller, body: TwoFactorCode) -> Outcome<RecoveryCodes> {
        let codes = self.core.turn_on_two_factor(caller.viewer()?, &body.code, caller.origin.address).await;
        Ok(RecoveryCodes { codes: codes.map_err(problem)? }.into())
    }

    async fn turn_off_two_factor(&self, caller: Caller) -> Outcome<()> {
        self.core.turn_off_two_factor(caller.viewer()?).await.map_err(problem)?;
        Ok(().into())
    }

    async fn reset_two_factor(&self, caller: Caller, account_id: String) -> Outcome<()> {
        self.core.reset_two_factor(caller.viewer()?, number(&account_id)?).await.map_err(problem)?;
        Ok(().into())
    }

    async fn get_limits(&self, caller: Caller, account_id: String) -> Outcome<Limits> {
        let limits = self.core.limits(caller.viewer()?, number(&account_id)?).await;
        Ok(shown_limits(limits.map_err(problem)?).into())
    }

    async fn set_limits(&self, caller: Caller, account_id: String, body: Limits) -> Outcome<Limits> {
        let limits = self.core.set_limits(caller.viewer()?, number(&account_id)?, asked_limits(body)?).await;
        Ok(shown_limits(limits.map_err(problem)?).into())
    }

    async fn start_pairing(&self, caller: Caller, body: NewPairing) -> Outcome<Pairing> {
        let made = self.core.start_pairing(&body.device, &body.platform, caller.origin.address).map_err(problem)?;
        let core::Pairing { id, code, secret, expires_at } = made;
        Ok(Pairing { id, code, secret: secret.into(), expires_at: when(expires_at) }.into())
    }

    async fn claim_pairing(&self, _: Caller, pairing_id: String, body: PairingClaim) -> Outcome<PairingState> {
        let claimed = self.core.claim_pairing(&pairing_id, body.secret.expose()).await.map_err(problem)?;
        Ok(PairingState { approved: claimed.is_some(), signed_in: claimed.map(signed_in) }.into())
    }

    async fn find_pairing(&self, caller: Caller, body: PairingCode) -> Outcome<PairingRequest> {
        let asking = self.core.find_pairing(&body.code, caller.origin.address).map_err(problem)?;
        let core::Asking { id, device, platform, address, expires_at } = asking;
        let address = address.to_string();
        Ok(PairingRequest { id, device, platform, address, expires_at: when(expires_at) }.into())
    }

    async fn answer_pairing(&self, caller: Caller, pairing_id: String, body: PairingAnswer) -> Outcome<()> {
        let account = body.account_id.as_deref().map(number).transpose()?;
        let (viewer, address) = (caller.viewer()?, caller.origin.address);
        let answer = self.core.answer_pairing(viewer, &pairing_id, &body.code, body.approve, account, address);
        answer.await.map_err(problem)?;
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

impl SettingsApi for App {
    async fn get_settings(&self, _: Caller) -> Outcome<Settings> {
        Ok(settings(self.core.settings().await.map_err(problem)?).into())
    }

    async fn change_settings(&self, _: Caller, body: SettingsChange) -> Outcome<Settings> {
        let sign_in_screen = body.sign_in_screen.map(|s| match s {
            SignInScreen::Names => core::SignInScreen::Names,
            // The contract's checks have refused `Unknown` already.
            SignInScreen::Profiles | SignInScreen::Unknown => core::SignInScreen::Profiles,
        });
        let change = core::SettingsChange {
            server_name: body.server_name,
            name_colouring: body.name_colouring,
            name_spans: body.name_spans.map(|spans| spans.into_iter().map(span_of).collect()),
            name_mark: body.name_mark.map(mark_of),
            adults_manage_kids: body.adults_manage_kids,
            sign_in_screen,
            profiles_away: body.profiles_away,
            parents_pin: body.parents_pin.map(text),
        };
        Ok(settings(self.core.change_settings(change).await.map_err(problem)?).into())
    }
}

impl TasksApi for App {
    async fn list_tasks(&self, _: Caller) -> Outcome<TaskList> {
        let tasks = self.core.tasks().await.map_err(problem)?;
        Ok(TaskList { tasks: tasks.into_iter().map(task).collect() }.into())
    }

    async fn start_task(&self, _: Caller, body: TaskStart) -> Outcome<Task> {
        let job = match body.job {
            Job::Housekeeping => core::Job::Housekeeping,
            // The contract's checks have refused it already.
            Job::Unknown => return Err(Problem::not_found()),
        };
        Ok(task(self.core.start_job(job).await.map_err(problem)?).into())
    }

    async fn get_task(&self, _: Caller, task_id: String) -> Outcome<Task> {
        Ok(task(self.core.task(number(&task_id)?).await.map_err(problem)?).into())
    }

    async fn cancel_task(&self, _: Caller, task_id: String) -> Outcome<()> {
        self.core.cancel_task(number(&task_id)?).await.map_err(problem)?;
        Ok(().into())
    }
}

impl ItemsApi for App {}

impl PlaybackApi for App {}

impl ScreensApi for App {}
