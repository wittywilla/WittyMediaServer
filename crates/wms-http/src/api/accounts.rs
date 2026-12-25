// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Accounts, sessions, sign-in, profiles, two-factor and pairing.

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use wms_api::{Outcome, Problem, server::AccountsApi};
use wms_core as core;

use super::*;
use crate::{App, Caller};

fn signed_in(s: core::SignedIn) -> SignedIn {
    SignedIn { token: s.token.into(), account: account(s.account) }
}

fn feature(f: core::Feature) -> LimitFeature {
    match f {
        core::Feature::Games => LimitFeature::Games,
        core::Feature::Recordings => LimitFeature::Recordings,
        core::Feature::Downloads => LimitFeature::Downloads,
        core::Feature::Sharing => LimitFeature::Sharing,
        core::Feature::Comments => LimitFeature::Comments,
        core::Feature::WatchParties => LimitFeature::WatchParties,
        core::Feature::RemoteControl => LimitFeature::RemoteControl,
        core::Feature::Away => LimitFeature::Away,
        core::Feature::EditProfile => LimitFeature::EditProfile,
        core::Feature::EditLayout => LimitFeature::EditLayout,
        core::Feature::Activity => LimitFeature::Activity,
        core::Feature::SeePlaces => LimitFeature::SeePlaces,
    }
}

pub(super) fn shown_limits(l: core::Limits) -> Limits {
    let ages = |a: core::AgeLimit| AgeLimit { age: a.age.into(), unrated: a.unrated };
    let ids = |set: &std::collections::BTreeSet<i64>| set.iter().map(i64::to_string).collect::<Vec<_>>();
    let titles = |t: core::Titles| {
        (!t.is_empty()).then(|| LimitTitles {
            item_ids: (!t.items.is_empty()).then(|| ids(&t.items)),
            show_ids: (!t.shows.is_empty()).then(|| ids(&t.shows)),
            collection_ids: (!t.collections.is_empty()).then(|| ids(&t.collections)),
        })
    };
    let k = l.kinds;
    Limits {
        ages: l.ages.map(ages),
        kinds: (!k.is_none()).then(|| KindAges {
            film: k.film.map(ages),
            tv: k.tv.map(ages),
            game: k.game.map(ages),
            music: k.music.map(ages),
            book: k.book.map(ages),
        }),
        library_ids: l.libraries.map(|set| ids(&set)),
        only_genres: l.only_genres,
        blocked_genres: (!l.blocked_genres.is_empty()).then_some(l.blocked_genres),
        blocked_tags: (!l.blocked_tags.is_empty()).then_some(l.blocked_tags),
        allowed: titles(l.allowed),
        blocked: titles(l.blocked),
        channels: l.channels.map(|c| ChannelLimit { library: c.library, tuner: c.tuner }),
        off: (!l.off.is_empty()).then(|| l.off.into_iter().map(feature).collect()),
        time: l.time.map(|t| TimeRules {
            school_day_minutes: (t.school_day_minutes > 0).then(|| t.school_day_minutes.into()),
            weekend_minutes: (t.weekend_minutes > 0).then(|| t.weekend_minutes.into()),
            from: t.from,
            school_night_until: t.school_night_until,
            weekend_until: t.weekend_until,
            episodes_a_day: (t.episodes_a_day > 0).then(|| t.episodes_a_day.into()),
        }),
        kept_on_device: l.kept_on_device.then_some(true),
        last_day: l.last_day,
    }
}

/// Ids from a request. `field` is where the list is.
fn asked_ids(list: Option<Vec<String>>, field: &str) -> Result<std::collections::BTreeSet<i64>, Problem> {
    let ids = list
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(i, id)| id.parse().map_err(|_| Problem::from(Invalid::new(&format!("{field}/{i}"), "isn't an id"))));
    ids.collect()
}

pub(super) fn time_rules(t: TimeRules) -> Result<core::TimeRules, Problem> {
    let minutes = |m: Option<i32>| u16::try_from(m.unwrap_or(0)).map_err(|e| Problem::internal(&e));
    Ok(core::TimeRules {
        school_day_minutes: minutes(t.school_day_minutes)?,
        weekend_minutes: minutes(t.weekend_minutes)?,
        from: t.from,
        school_night_until: t.school_night_until,
        weekend_until: t.weekend_until,
        episodes_a_day: minutes(t.episodes_a_day)?,
    })
}

fn asked_limits(l: Limits) -> Result<core::Limits, Problem> {
    let ages = |a: Option<AgeLimit>| -> Result<Option<core::AgeLimit>, Problem> {
        // The contract's checks have made sure it fits.
        let Some(a) = a else { return Ok(None) };
        let age = u8::try_from(a.age).map_err(|e| Problem::internal(&e))?;
        Ok(Some(core::AgeLimit { age, unrated: a.unrated }))
    };
    let titles = |t: Option<LimitTitles>, field: &str| -> Result<core::Titles, Problem> {
        let t = t.unwrap_or_default();
        Ok(core::Titles {
            items: asked_ids(t.item_ids, &format!("{field}/itemIds"))?,
            shows: asked_ids(t.show_ids, &format!("{field}/showIds"))?,
            collections: asked_ids(t.collection_ids, &format!("{field}/collectionIds"))?,
        })
    };
    let k = l.kinds.unwrap_or_default();
    let mut off = std::collections::BTreeSet::new();
    for (i, f) in l.off.unwrap_or_default().into_iter().enumerate() {
        off.insert(match f {
            LimitFeature::Games => core::Feature::Games,
            LimitFeature::Recordings => core::Feature::Recordings,
            LimitFeature::Downloads => core::Feature::Downloads,
            LimitFeature::Sharing => core::Feature::Sharing,
            LimitFeature::Comments => core::Feature::Comments,
            LimitFeature::WatchParties => core::Feature::WatchParties,
            LimitFeature::RemoteControl => core::Feature::RemoteControl,
            LimitFeature::Away => core::Feature::Away,
            LimitFeature::EditProfile => core::Feature::EditProfile,
            LimitFeature::EditLayout => core::Feature::EditLayout,
            LimitFeature::Activity => core::Feature::Activity,
            LimitFeature::SeePlaces => core::Feature::SeePlaces,
            LimitFeature::Unknown => {
                return Err(Invalid::new(&format!("/off/{i}"), "isn't something that can be turned off").into());
            }
        });
    }
    let time = l.time.map(time_rules).transpose()?;
    Ok(core::Limits {
        ages: ages(l.ages)?,
        kinds: core::KindAges {
            film: ages(k.film)?,
            tv: ages(k.tv)?,
            game: ages(k.game)?,
            music: ages(k.music)?,
            book: ages(k.book)?,
        },
        libraries: l.library_ids.map(|ids| asked_ids(Some(ids), "/libraryIds")).transpose()?,
        only_genres: l.only_genres,
        blocked_genres: l.blocked_genres.unwrap_or_default(),
        blocked_tags: l.blocked_tags.unwrap_or_default(),
        allowed: titles(l.allowed, "/allowed")?,
        blocked: titles(l.blocked, "/blocked")?,
        // Only an answer to what was asked for lends anything.
        lent: core::Titles::default(),
        channels: l.channels.map(|c| core::Channels { library: c.library, tuner: c.tuner }),
        off,
        // The core keeps the ones there are: they are changed with setModuleSwitches.
        modules_off: std::collections::BTreeSet::new(),
        time: time.filter(|t| !t.is_empty()),
        kept_on_device: l.kept_on_device.unwrap_or(false),
        last_day: l.last_day,
    })
}

/// Screen time as the contract says it.
fn reason(r: core::Reason) -> ScreenTimeReason {
    match r {
        core::Reason::Allowance => ScreenTimeReason::Allowance,
        core::Reason::Bedtime => ScreenTimeReason::Bedtime,
        core::Reason::Early => ScreenTimeReason::Early,
        core::Reason::Episodes => ScreenTimeReason::Episodes,
    }
}

/// 20261222 as 2026-12-22.
pub(super) fn day(number: i32) -> String {
    format!("{:04}-{:02}-{:02}", number / 10_000, number / 100 % 100, number % 100)
}

fn activity(a: core::Activity) -> Activity {
    let refused = |r: core::RefusedThen| {
        let (times, at) = (r.times, when(r.at));
        let blank = |kind| RefusedRequest { kind, item_id: None, title: None, feature: None, reason: None, times, at };
        match r.what {
            core::Refused::Title { item, title } => {
                RefusedRequest { item_id: Some(item.to_string()), title: Some(title), ..blank(RefusedKind::Title) }
            }
            core::Refused::Feature(f) => RefusedRequest { feature: Some(feature(f)), ..blank(RefusedKind::Feature) },
            core::Refused::Time(r) => RefusedRequest { reason: Some(reason(r)), ..blank(RefusedKind::Time) },
        }
    };
    let watched = |w: core::Watched| WatchedTitle {
        day: day(w.day),
        item_id: w.item.to_string(),
        title: w.title,
        show: w.show,
        seconds: w.seconds,
        at: when(w.at),
    };
    let days = |d: core::DayTime| ActivityDay { day: day(d.day), used_seconds: d.used, extra_seconds: d.extra };
    Activity {
        screen_time: screen_time(a.now),
        days: a.days.into_iter().map(days).collect(),
        watched: a.watched.into_iter().map(watched).collect(),
        refused: a.refused.into_iter().map(refused).collect(),
    }
}

fn shown_stream_limits(l: core::StreamLimits) -> StreamLimits {
    // The rules keep both far below what an i32 holds.
    let number = |n: u32| i32::try_from(n).unwrap_or(i32::MAX);
    StreamLimits { max_height: number(l.max_height), max_kbps: number(l.max_kbps) }
}

pub(crate) fn screen_time(v: core::Verdict) -> ScreenTime {
    ScreenTime {
        allowed: v.allowed,
        reason: v.reason.map(reason),
        message: v.reason.map(|_| v.message().to_owned()),
        allowance_seconds: v.allowance.map(i64::from),
        used_seconds: v.used.into(),
        extra_seconds: v.extra.into(),
        remaining_seconds: v.remaining.map(i64::from),
        until: v.until.map(|t| when(t.as_second())),
        next_at: v.next_at.map(|t| when(t.as_second())),
    }
}

pub(crate) fn time_asked(a: core::TimeAsked) -> TimeAsked {
    TimeAsked { minutes: a.minutes.into(), asked_at: when(a.at), given: a.answer.map(i32::from) }
}

/// The same choices in the contract's words: the two are written alike.
fn preferences(kept: &wms_core::Preferences) -> Result<Preferences, Problem> {
    serde_json::to_value(kept).and_then(serde_json::from_value).map_err(|e| Problem::internal(&e))
}

fn filters(kept: &wms_core::ContentFilters) -> Result<ContentFilters, Problem> {
    serde_json::to_value(kept).and_then(serde_json::from_value).map_err(|e| Problem::internal(&e))
}

/// The switches the installed modules declare, as they are for one profile, and the ones that are off that no installed
/// module declares.
fn shown_switches(kept: core::ModuleSwitches, all: Vec<wms_modules::Switches>) -> ModuleSwitches {
    let core::ModuleSwitches { off, seen } = kept;
    let declared: std::collections::BTreeSet<&String> =
        all.iter().flat_map(|m| m.switches.iter().map(|(id, _)| id)).collect();
    let gone = off.iter().filter(|id| !declared.contains(id)).cloned().collect();
    let one =
        |(id, label): (String, String)| ModuleSwitch { off: off.contains(&id), new: !seen.contains(&id), id, label };
    let group = |m: wms_modules::Switches| ModuleSwitchGroup {
        module: m.module,
        name: m.name,
        enabled: m.enabled,
        switches: m.switches.into_iter().map(one).collect(),
    };
    ModuleSwitches { modules: all.into_iter().map(group).collect(), gone }
}

impl App {
    /// Every installed module's switches. Asked for before what an account has of them: from then on a child's profile
    /// has the ones nobody decided on off, also those of a module that never started.
    async fn all_switches(&self) -> Result<Vec<wms_modules::Switches>, Problem> {
        self.running_modules()?.parental_switches().await.map_err(modules::trouble)
    }

    /// Whether the first account can be made without the setup code: at the server's own computer, and on the home
    /// network when the config file says so.
    pub(super) fn sets_up_freely(&self, caller: &Caller) -> bool {
        caller.origin.here || (self.setup_from_home && caller.origin.home)
    }
}

impl AccountsApi for App {
    async fn create_first_account(&self, caller: Caller, body: FirstAccount) -> Outcome<SignedIn> {
        let code = body.setup_code.unwrap_or_default();
        let code = (!self.sets_up_freely(&caller)).then_some(code.as_str());
        let password = text(body.password);
        let made = self.core.create_first_account(&body.name, password, body.device, code, caller.origin);
        let made = made.await.map_err(problem)?;
        if body.acknowledged_legal == Some(true) {
            self.core.acknowledge_notice().await.map_err(problem)?;
        }
        Ok(signed_in(made).into())
    }

    async fn list_sessions(&self, caller: Caller) -> Outcome<SessionList> {
        let viewer = caller.viewer()?;
        let sessions = self.core.sessions(viewer).await.map_err(problem)?.into_iter().map(|s| Session {
            current: s.id == viewer.session,
            id: s.id.to_string(),
            account_id: s.account.to_string(),
            account_name: s.account_name,
            device: s.device,
            created_at: when(s.created_at),
            last_seen_at: when(s.last_seen_at),
            expires_at: when(s.expires_at),
            address: s.address,
            place: s.place,
            via: s.via,
            streaming: s.streaming,
            plain_away: s.plain_away,
        });
        Ok(SessionList { sessions: sessions.collect() }.into())
    }

    async fn create_session(&self, caller: Caller, body: Credentials) -> Outcome<SignedIn> {
        let made = self.core.sign_in(&body.name, body.password.map(text), body.code, body.device, caller.origin);
        let made = made.await.map_err(problem)?;
        self.tell_of_sign_in(&made).await;
        Ok(signed_in(made).into())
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
        self.screens.forget(session);
        Ok(().into())
    }

    async fn delete_other_sessions(&self, caller: Caller) -> Outcome<EndedCount> {
        let ended = self.core.sign_out_others(caller.viewer()?).await.map_err(problem)?;
        Ok(EndedCount { ended: i32::try_from(ended).unwrap_or(i32::MAX) }.into())
    }

    async fn create_stream_token(&self, caller: Caller, body: StreamTokenRequest) -> Outcome<StreamToken> {
        let (token, ends) = self.core.stream_token(caller.viewer()?, &body.scope).map_err(problem)?;
        Ok(StreamToken { token: token.into(), expires_at: when(ends) }.into())
    }

    async fn set_my_corner(&self, caller: Caller, body: CornerChoice) -> Outcome<Account> {
        let chosen = self.core.set_my_corner(caller.viewer()?, body.show_username).await;
        Ok(account(chosen.map_err(problem)?).into())
    }

    async fn get_my_preferences(&self, caller: Caller) -> Outcome<Preferences> {
        Ok(preferences(&self.core.my_preferences(caller.viewer()?).await.map_err(problem)?)?.into())
    }

    async fn change_my_preferences(&self, caller: Caller, body: PreferencesChange) -> Outcome<Preferences> {
        let change = match serde_json::to_value(&body) {
            Ok(serde_json::Value::Object(change)) => change,
            _ => serde_json::Map::new(),
        };
        let now = self.core.change_my_preferences(caller.viewer()?, change).await.map_err(problem)?;
        Ok(preferences(&now)?.into())
    }

    async fn get_my_ui(&self, caller: Caller) -> Outcome<UiDocument> {
        Ok(UiDocument { document: self.core.my_ui(caller.viewer()?).await.map_err(problem)? }.into())
    }

    async fn set_my_ui(&self, caller: Caller, body: UiDocument) -> Outcome<UiDocument> {
        let kept = self.core.set_my_ui(caller.viewer()?, body.document).await.map_err(problem)?;
        Ok(UiDocument { document: kept }.into())
    }

    async fn get_security(&self, caller: Caller) -> Outcome<SecurityReport> {
        let s = self.core.security(caller.viewer()?).await.map_err(problem)?;
        let count = |n: u32| i32::try_from(n).unwrap_or(i32::MAX);
        let weak_accounts = s
            .weak
            .into_iter()
            .map(|w| WeakAccount { id: w.id.to_string(), name: w.name, admin: w.admin, unknown: w.unknown })
            .collect();
        let (admins, plain) = (count(s.admins_without_two_factor), count(s.plain_sessions));
        let now = jiff::Timestamp::now();
        let lockouts = s
            .lockouts
            .into_iter()
            .map(|l| Lockout {
                address: l.address.map(|a| a.to_string()),
                name: l.name,
                tries: count(l.tries),
                since: now.checked_sub(l.since).unwrap_or(now).to_string(),
                until: now.checked_add(l.wait).unwrap_or(now).to_string(),
            })
            .collect();
        Ok(SecurityReport {
            weak_accounts,
            admins_without_two_factor: admins,
            plain_sessions: plain,
            lockouts,
            refused_lately: count(s.refused),
        }
        .into())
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
        let viewer = caller.viewer()?;
        let mut accounts = Vec::new();
        for a in self.core.accounts(viewer).await.map_err(problem)? {
            // Limits that can't be read are told of where they are changed.
            let last_day = self.core.limits(viewer, a.id).await.ok().and_then(|l| l.last_day);
            accounts.push(Account { last_day, ..account(a) });
        }
        Ok(AccountList { accounts }.into())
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
        // Its devices went with it: private connections read their list again.
        if let Some(p2p) = &self.p2p {
            p2p.accounts_changed().await;
        }
        Ok(().into())
    }

    async fn update_account(&self, caller: Caller, account_id: String, body: AccountInput) -> Outcome<Account> {
        let id = number(&account_id)?;
        let picture = kept_picture(body.picture)?;
        let changed = self
            .core
            .update_account(caller.viewer()?, id, &body.name, body.display_name, picture, body.show_username)
            .await;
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

    async fn get_content_filters(&self, caller: Caller, account_id: String) -> Outcome<ContentFilters> {
        let kept = self.core.content_filters_of(caller.viewer()?, number(&account_id)?).await;
        Ok(filters(&kept.map_err(problem)?)?.into())
    }

    async fn set_content_filters(
        &self,
        caller: Caller,
        account_id: String,
        body: ContentFiltersChange,
    ) -> Outcome<ContentFilters> {
        let account = number(&account_id)?;
        let change = match serde_json::to_value(&body) {
            Ok(serde_json::Value::Object(change)) => change,
            _ => serde_json::Map::new(),
        };
        let now = self.core.set_content_filters(caller.viewer()?, account, change).await;
        Ok(filters(&now.map_err(problem)?)?.into())
    }

    async fn get_limits(&self, caller: Caller, account_id: String) -> Outcome<Limits> {
        let limits = self.core.limits(caller.viewer()?, number(&account_id)?).await;
        Ok(shown_limits(limits.map_err(problem)?).into())
    }

    async fn set_limits(&self, caller: Caller, account_id: String, body: Limits) -> Outcome<Limits> {
        let account = number(&account_id)?;
        let limits = self.core.set_limits(caller.viewer()?, account, asked_limits(body)?).await.map_err(problem)?;
        // An address already given out was judged by the limits as they were: the player asks again and is judged anew.
        self.playbacks.end_account(account);
        Ok(shown_limits(limits).into())
    }

    async fn start_limits_anew(&self, caller: Caller, account_id: String) -> Outcome<Limits> {
        // A server without modules has no switches; one that can't tell which there are doesn't start anything.
        let all = match self.running_modules() {
            Ok(modules) => modules.parental_switches().await.map_err(modules::trouble)?,
            Err(_) => Vec::new(),
        };
        let switches = all.into_iter().flat_map(|m| m.switches).map(|(id, _)| id).collect();
        let limits = self.core.start_limits_anew(caller.viewer()?, number(&account_id)?, switches).await;
        Ok(shown_limits(limits.map_err(problem)?).into())
    }

    async fn get_module_switches(&self, caller: Caller, account_id: String) -> Outcome<ModuleSwitches> {
        let all = self.all_switches().await?;
        let kept = self.core.module_switches(caller.viewer()?, number(&account_id)?).await.map_err(problem)?;
        Ok(shown_switches(kept, all).into())
    }

    async fn list_new_module_switches(&self, caller: Caller) -> Outcome<ModuleSwitches> {
        if !self.core.may_add(caller.viewer()?, core::Role::Kids).await.map_err(problem)? {
            return Err(Problem::forbidden());
        }
        let all = self.all_switches().await?;
        let off = all.iter().flat_map(|m| m.switches.iter().map(|(id, _)| id.clone())).collect();
        Ok(shown_switches(core::ModuleSwitches { off, ..Default::default() }, all).into())
    }

    async fn set_module_switches(
        &self,
        caller: Caller,
        account_id: String,
        body: ModuleSwitchesChange,
    ) -> Outcome<ModuleSwitches> {
        let change = body.switches.into_iter().map(|s| (s.id, s.off)).collect();
        let all = self.all_switches().await?;
        let kept = self.core.set_module_switches(caller.viewer()?, number(&account_id)?, change).await;
        Ok(shown_switches(kept.map_err(problem)?, all).into())
    }

    async fn get_screen_time(&self, caller: Caller, account_id: String) -> Outcome<ScreenTime> {
        let verdict = self.core.screen_time(caller.viewer()?, number(&account_id)?).await;
        Ok(screen_time(verdict.map_err(problem)?).into())
    }

    async fn give_extra_time(&self, caller: Caller, account_id: String, body: ExtraTime) -> Outcome<ScreenTime> {
        let minutes = u16::try_from(body.minutes).map_err(|e| Problem::internal(&e))?;
        let (viewer, account) = (caller.viewer()?, number(&account_id)?);
        let asked = self.core.time_asked(viewer, account).await.map_err(problem)?;
        let verdict = self.core.give_extra_time(viewer, account, minutes).await.map_err(problem)?;
        if asked.is_some_and(|a| a.answer.is_none()) {
            self.tell_of_time_answer(account, minutes).await;
        }
        Ok(screen_time(verdict).into())
    }

    async fn get_time_request(&self, caller: Caller, account_id: String) -> Outcome<TimeAsked> {
        let asked = self.core.time_asked(caller.viewer()?, number(&account_id)?).await.map_err(problem)?;
        Ok(asked.map(time_asked).ok_or_else(Problem::not_found)?.into())
    }

    async fn refuse_extra_time(&self, caller: Caller, account_id: String) -> Outcome<()> {
        let account = number(&account_id)?;
        self.core.refuse_time(caller.viewer()?, account).await.map_err(problem)?;
        self.tell_of_time_answer(account, 0).await;
        Ok(().into())
    }

    async fn get_title_requests(&self, caller: Caller, account_id: String) -> Outcome<AskedTitles> {
        self.title_requests_of(&caller, number(&account_id)?).await
    }

    async fn answer_title_request(
        &self,
        caller: Caller,
        account_id: String,
        request_id: String,
        body: TitleRequestAnswer,
    ) -> Outcome<TitleRequest> {
        let item = body.item_id.as_deref().map(number).transpose()?;
        let answer = match body.answer {
            TitleAnswerKind::Once => "once",
            TitleAnswerKind::Today => "today",
            TitleAnswerKind::No | TitleAnswerKind::Unknown => "no",
        };
        self.answer_title_of(&caller, number(&account_id)?, number(&request_id)?, answer, item).await
    }

    async fn get_activity(&self, caller: Caller, account_id: String, query: GetActivityQuery) -> Outcome<Activity> {
        let days = u16::try_from(query.days.unwrap_or(14)).map_err(|e| Problem::internal(&e))?;
        let report = self.core.activity(caller.viewer()?, number(&account_id)?, days).await;
        Ok(activity(report.map_err(problem)?).into())
    }

    async fn clear_activity(&self, caller: Caller, account_id: String) -> Outcome<()> {
        self.core.clear_activity(caller.viewer()?, number(&account_id)?).await.map_err(problem)?;
        Ok(().into())
    }

    async fn get_stream_limits(&self, caller: Caller, account_id: String) -> Outcome<StreamLimits> {
        let limits = self.core.stream_limits(caller.viewer()?, number(&account_id)?).await;
        Ok(shown_stream_limits(limits.map_err(problem)?).into())
    }

    async fn set_stream_limits(&self, caller: Caller, account_id: String, body: StreamLimits) -> Outcome<StreamLimits> {
        let count = |n: i32| u32::try_from(n).map_err(|e| Problem::internal(&e));
        let limits = core::StreamLimits { max_height: count(body.max_height)?, max_kbps: count(body.max_kbps)? };
        let set = self.core.set_stream_limits(caller.viewer()?, number(&account_id)?, limits).await;
        Ok(shown_stream_limits(set.map_err(problem)?).into())
    }

    async fn start_pairing(&self, caller: Caller, body: NewPairing) -> Outcome<Pairing> {
        let made = self.core.start_pairing(&body.device, &body.platform, caller.origin.address).await;
        let core::Pairing { id, code, secret, pin, expires_at } = made.map_err(problem)?;
        let (pin, pin_expires_at) = shown_pin(pin);
        Ok(Pairing { id, code, secret: secret.into(), pin, pin_expires_at, expires_at: when(expires_at) }.into())
    }

    async fn claim_pairing(&self, _: Caller, pairing_id: String, body: PairingClaim) -> Outcome<PairingState> {
        let claimed = self.core.claim_pairing(&pairing_id, body.secret.expose()).await.map_err(problem)?;
        let state = match claimed {
            core::Claim::Waiting(pin) => {
                let (pin, pin_expires_at) = shown_pin(pin);
                PairingState { approved: false, pin, pin_expires_at, signed_in: None }
            }
            core::Claim::SignedIn(s) => {
                self.tell_of_sign_in(&s).await;
                PairingState { approved: true, pin: None, pin_expires_at: None, signed_in: Some(signed_in(*s)) }
            }
        };
        Ok(state.into())
    }

    async fn find_pairing(&self, caller: Caller, body: PairingCode) -> Outcome<PairingRequest> {
        let asking = self.core.find_pairing(&body.code, caller.origin.address).map_err(problem)?;
        let core::Asking { id, device, platform, address, expires_at } = asking;
        let address = address.to_string();
        let pin_needed = self.core.pairing_needs_pin();
        Ok(PairingRequest { id, device, platform, address, pin_needed, expires_at: when(expires_at) }.into())
    }

    async fn answer_pairing(&self, caller: Caller, pairing_id: String, body: PairingAnswer) -> Outcome<()> {
        let account = body.account_id.as_deref().map(number).transpose()?;
        let (viewer, address) = (caller.viewer()?, caller.origin.address);
        let answer = core::Answer { code: &body.code, pin: body.pin.as_deref(), approve: body.approve, account };
        self.core.answer_pairing(viewer, &pairing_id, answer, address).await.map_err(problem)?;
        Ok(().into())
    }

    async fn invite_device(&self, caller: Caller, body: NewDeviceInvite) -> Outcome<DeviceInvite> {
        let account = body.account_id.as_deref().map(number).transpose()?;
        let core::Invite { id, code, expires_at } =
            self.core.invite_device(caller.viewer()?, account).await.map_err(problem)?;
        Ok(DeviceInvite { id, code, expires_at: when(expires_at) }.into())
    }

    async fn get_device_invite(&self, caller: Caller, invite_id: String) -> Outcome<DeviceInviteState> {
        let core::InviteState { used_by, expires_at } =
            self.core.invite_state(caller.viewer()?, &invite_id).map_err(problem)?;
        Ok(DeviceInviteState { used_by, expires_at: when(expires_at) }.into())
    }

    async fn cancel_device_invite(&self, caller: Caller, invite_id: String) -> Outcome<()> {
        self.core.cancel_invite(caller.viewer()?, &invite_id).map_err(problem)?;
        Ok(().into())
    }

    async fn challenge_invite(&self, _: Caller, body: InviteQuestion) -> Outcome<InviteChallenge> {
        let (find, nonce) = (key(&body.find, "/find")?, key(&body.nonce, "/nonce")?);
        let made = self.core.challenge_invite(&find, &nonce).map_err(problem)?;
        let server_id = self.core.server_id().to_owned();
        Ok(InviteChallenge { server_id, nonce: in_hex(&made.nonce), proof: in_hex(&made.proof) }.into())
    }

    async fn answer_invite(&self, caller: Caller, body: InviteProof) -> Outcome<SignedIn> {
        let InviteProof { find, nonce, server_nonce, proof, device, platform } = body;
        let (find, proof) = (key(&find, "/find")?, key(&proof, "/proof")?);
        let nonces = (&key(&nonce, "/nonce")?, &key(&server_nonce, "/serverNonce")?);
        let made = self.core.answer_invite(&find, nonces, &proof, (&device, &platform), caller.origin.address);
        let made = made.await.map_err(problem)?;
        self.tell_of_sign_in(&made).await;
        Ok(signed_in(made).into())
    }

    async fn redeem_invite(&self, caller: Caller, body: InviteCode) -> Outcome<SignedIn> {
        let InviteCode { code, device, platform } = body;
        let made =
            self.core.redeem_invite(&code, caller.device_key.as_deref(), &device, &platform, caller.origin.address);
        let made = made.await.map_err(problem)?;
        self.tell_of_sign_in(&made).await;
        Ok(signed_in(made).into())
    }
}

/// The PIN a device shows, and when the next one follows.
fn shown_pin(pin: Option<core::Pin>) -> (Option<String>, Option<String>) {
    pin.map(|p| (p.shown, when(p.ends_at))).unzip()
}

/// 32 bytes in hex, as a field has them.
fn key(text: &str, field: &str) -> Result<[u8; 32], Problem> {
    let wrong =
        || Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid", "That isn't 32 bytes in hex.").field(field);
    let mut out = [0; 32];
    if text.len() != 64 || !text.is_ascii() {
        return Err(wrong());
    }
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).map_err(|_| wrong())?;
    }
    Ok(out)
}

fn in_hex(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_shows_what_is_off_what_is_new_and_what_is_gone() {
        let kept = core::ModuleSwitches {
            off: ["tv.live".to_owned(), "gone.shop".to_owned()].into(),
            seen: ["tv.live".to_owned(), "tv.guide".to_owned()].into(),
        };
        let switch = |id: &str| (id.to_owned(), format!("About {id}"));
        let all = vec![wms_modules::Switches {
            module: "tv".into(),
            name: "TV".into(),
            enabled: false,
            switches: vec![switch("tv.live"), switch("tv.guide"), switch("tv.dvr")],
        }];
        let shown = shown_switches(kept, all);
        assert_eq!(shown.gone, ["gone.shop"], "off, though nothing here declares it");
        let states: Vec<_> = shown.modules[0].switches.iter().map(|s| (s.id.as_str(), s.off, s.new)).collect();
        assert_eq!(states, [("tv.live", true, false), ("tv.guide", false, false), ("tv.dvr", false, true)]);
    }
}
