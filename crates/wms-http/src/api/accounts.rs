// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Accounts, sessions, sign-in, profiles, two-factor and pairing.

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::AccountsApi};
use wms_core as core;

use super::*;
use crate::{App, Caller};

fn signed_in(s: core::SignedIn) -> SignedIn {
    SignedIn { token: s.token.into(), account: account(s.account) }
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
