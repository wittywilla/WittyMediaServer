// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a person sees and chooses about themselves.

use witty_client_api::{Invalid, Secret};
use wms_api::{Outcome, Problem, server::MeApi};
use wms_play::plan::Choice;

use super::accounts::{screen_time, shown_limits, time_asked, time_rules};
use super::*;
use crate::{App, Caller, play::PlayRules};

/// What the request carries to show a parent agrees. `None` when it carries nothing.
fn consent(
    pin: Option<Secret>,
    name: Option<String>,
    password: Option<Secret>,
    code: Option<String>,
) -> Result<Option<core::Consent>, Problem> {
    let wrong = |field: &str, words: &str| Problem::from(Invalid::new(field, words));
    match (pin, name, password) {
        (Some(pin), None, None) => Ok(Some(core::Consent::Pin(text(pin)))),
        (None, Some(name), Some(password)) => {
            Ok(Some(core::Consent::Password { name, password: text(password), code }))
        }
        (None, None, None) => Ok(None),
        (Some(_), ..) => Err(wrong("/parentsPin", "Give the parents' PIN, or a name and password, not both.")),
        (None, None, Some(_)) => Err(wrong("/name", "Whose password it is has to be said.")),
        (None, Some(_), None) => Err(wrong("/password", "A name needs its password.")),
    }
}

/// A stored choice, in the contract's words.
fn shown_choice(c: &Choice) -> StreamingChoice {
    let number = |n: u32| i32::try_from(n).ok().filter(|n| *n > 0);
    let limited = *c != Choice { set: c.set, ..Choice::default() };
    let mode = match (c.set, limited) {
        (false, _) => StreamingChoiceMode::Auto,
        (true, false) => StreamingChoiceMode::Original,
        (true, true) => StreamingChoiceMode::Limits,
    };
    StreamingChoice {
        mode,
        max_height: number(c.max_height),
        max_kbps: number(c.max_kbps),
        video_codec: (c.video_codec == "h264").then_some(StreamingCodec::H264),
        audio_kbps: number(c.audio_kbps),
        audio_channels: number(c.audio_channels),
    }
}

/// A choice from a request. `field` is where it is.
fn asked_choice(c: Option<StreamingChoice>, field: &str) -> Result<Choice, Problem> {
    let Some(c) = c else { return Ok(Choice::default()) };
    let number = |n: Option<i32>| n.and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
    let limits = Choice {
        set: true,
        max_height: number(c.max_height),
        max_kbps: number(c.max_kbps),
        video_codec: c.video_codec.map_or_else(String::new, |_| "h264".into()),
        audio_kbps: number(c.audio_kbps),
        audio_channels: number(c.audio_channels),
    };
    let none = limits == Choice { set: true, ..Choice::default() };
    match c.mode {
        StreamingChoiceMode::Limits => {
            // Values that aren't offered are refused rather than quietly dropped.
            if none || limits.clone().cleaned() != limits {
                return Err(Invalid::new(field, "Give at least one limit, with values that are offered.").into());
            }
            Ok(limits)
        }
        StreamingChoiceMode::Auto | StreamingChoiceMode::Original if !none => {
            Err(Invalid::new(field, "Only the limits mode takes limits.").into())
        }
        StreamingChoiceMode::Auto => Ok(Choice::default()),
        StreamingChoiceMode::Original => Ok(Choice { set: true, ..Choice::default() }),
        StreamingChoiceMode::Unknown => Err(Invalid::new(field, "Choose auto, original or limits.").into()),
    }
}

/// The choices as they're kept: two short forms, such as `h720-b4000`, with `;` between them.
pub(super) fn kept_choices(kept: Option<&str>) -> (Choice, Choice) {
    let (home, away) = kept.and_then(|k| k.split_once(';')).unwrap_or_default();
    (Choice::parse(home), Choice::parse(away))
}

impl App {
    /// The account's saved choices, for home and for away.
    async fn saved_choices(&self, viewer: &core::Viewer) -> Result<(Choice, Choice), Problem> {
        let kept = self.core.my_choice(viewer, core::STREAMING).await.map_err(problem)?;
        Ok(kept_choices(kept.as_deref()))
    }

    /// What a playback is made to: what the device asked for, or else what the account saved for where it is.
    pub(super) async fn streaming_choice(&self, caller: &Caller, asked: Option<&str>) -> Result<Choice, Problem> {
        let asked = asked.map(Choice::parse).unwrap_or_default();
        if asked.set {
            return Ok(asked);
        }
        let (home, away) = self.saved_choices(caller.viewer()?).await?;
        Ok(if caller.origin.home { home } else { away })
    }

    async fn my_limits(&self, viewer: &core::Viewer) -> Result<MyLimits, Problem> {
        // Read again, so that a change just made is what's shown.
        let limits = self.core.limits(viewer, viewer.account.id).await.map_err(problem)?;
        let mut viewer = viewer.clone();
        viewer.limits = limits.clone();
        let verdict = self.core.screen_time(&viewer, viewer.account.id).await.map_err(problem)?;
        let (parents_pin_set, pin_to_leave) = self.core.parents_pin_state(&viewer).await.map_err(problem)?;
        let can = |f| limits.can(f);
        let adult = viewer.account.role.is_adult();
        let features = MyFeatures {
            games: can(core::Feature::Games),
            recordings: can(core::Feature::Recordings),
            downloads: can(core::Feature::Downloads),
            sharing: adult && can(core::Feature::Sharing),
            comments: can(core::Feature::Comments),
            write_comments: adult && can(core::Feature::Comments),
            watch_parties: can(core::Feature::WatchParties),
            remote_control: can(core::Feature::RemoteControl),
            away: can(core::Feature::Away),
            edit_profile: can(core::Feature::EditProfile),
            edit_layout: can(core::Feature::EditLayout),
            activity: can(core::Feature::Activity),
            see_places: can(core::Feature::SeePlaces),
            live_tv: limits.allows_channels(true) || limits.allows_channels(false),
            tuner_channels: limits.allows_channels(true),
            library_channels: limits.allows_channels(false),
        };
        let theirs = self.core.my_stream_limits(&viewer).await.map_err(problem)?;
        let rules = PlayRules::of(&self.core.settings().await.map_err(problem)?).held_to(theirs);
        let stream = stream_cap(rules.limits_for(false), rules.limits_for(true));
        let limited = !limits.is_none();
        let shown = shown_limits(limits);
        Ok(MyLimits {
            stream,
            limited,
            role: role(viewer.account.role),
            ages: shown.ages,
            kinds: shown.kinds,
            time: shown.time,
            features,
            screen_time: screen_time(verdict),
            may_ask_for_titles: self.core.limits(&viewer, viewer.account.id).await.map_err(problem)?.keeps_titles(),
            time_asked: self.core.time_asked(&viewer, viewer.account.id).await.map_err(problem)?.map(time_asked),
            parents_pin_set,
            pin_to_leave,
        })
    }
}

impl MeApi for App {
    async fn get_my_limits(&self, caller: Caller) -> Outcome<MyLimits> {
        Ok(self.my_limits(caller.viewer()?).await?.into())
    }

    async fn change_my_limits(&self, caller: Caller, body: MyLimitsChange) -> Outcome<MyLimits> {
        let viewer = caller.viewer()?;
        let consent = consent(body.parents_pin, body.name, body.password, body.code)?;
        let k = body.kinds.unwrap_or_default();
        let kinds = [
            (core::MediaKind::Film, k.film),
            (core::MediaKind::Tv, k.tv),
            (core::MediaKind::Game, k.game),
            (core::MediaKind::Music, k.music),
            (core::MediaKind::Book, k.book),
        ];
        // The contract's checks have made sure every age fits.
        let age = |a: i32| i16::try_from(a).map_err(|e| Problem::internal(&e));
        let mut change = core::OwnLimitsChange {
            time: body.time.map(time_rules).transpose()?,
            max_age: body.max_age.map(age).transpose()?,
            kinds: Vec::new(),
        };
        for (kind, limit) in kinds {
            if let Some(limit) = limit {
                change.kinds.push((kind, age(limit)?));
            }
        }
        let changed = self.core.change_own_limits(viewer, change, consent, caller.origin.address);
        changed.await.map_err(problem)?;
        Ok(self.my_limits(viewer).await?.into())
    }

    async fn ask_for_extra_time(&self, caller: Caller, body: ExtraTimeRequest) -> Outcome<ScreenTime> {
        let consent = consent(body.parents_pin, body.name, body.password, body.code)?;
        let minutes = u16::try_from(body.minutes).map_err(|e| Problem::internal(&e))?;
        let given = self.core.ask_for_time(caller.viewer()?, minutes, consent, caller.origin.address);
        Ok(screen_time(given.await.map_err(problem)?).into())
    }

    async fn report_offline_time(&self, caller: Caller, body: OfflineTime) -> Outcome<OfflineTimeCounted> {
        let viewer = caller.viewer()?;
        let mut stretches = Vec::with_capacity(body.sessions.len());
        for s in &body.sessions {
            stretches.push(core::AwayStretch {
                id: s.id.clone(),
                started: time_of(&s.started_at, "/sessions")?,
                ended: time_of(&s.ended_at, "/sessions")?,
                seconds: u32::try_from(s.seconds).map_err(|e| Problem::internal(&e))?,
            });
        }
        let came = self.core.report_away(viewer, &stretches).await.map_err(problem)?;
        let words = caller.words(&self.core);
        let sessions = stretches
            .into_iter()
            .zip(came)
            .map(|(s, came)| {
                let (result, seconds, reason) = match came {
                    core::Reported::Counted(n) => (OfflineTimeResult::Counted, n, None),
                    core::Reported::Before => (OfflineTimeResult::Already, 0, None),
                    core::Reported::Refused(why) => (OfflineTimeResult::Refused, 0, Some(words.say(why).into_owned())),
                };
                OfflineSessionCounted { id: s.id, result, seconds: i64::from(seconds), reason }
            })
            .collect();
        let verdict = self.core.screen_time(viewer, viewer.account.id).await.map_err(problem)?;
        Ok(OfflineTimeCounted { sessions, screen_time: screen_time(verdict) }.into())
    }

    async fn request_extra_time(&self, caller: Caller, body: ExtraTime) -> Outcome<TimeAsked> {
        let viewer = caller.viewer()?;
        let minutes = u16::try_from(body.minutes).map_err(|e| Problem::internal(&e))?;
        let (asked, told) = self.core.request_time(viewer, minutes).await.map_err(problem)?;
        self.tell_of_time_asked(viewer, &asked, &told).await;
        Ok(time_asked(asked).into())
    }

    async fn get_my_title_requests(&self, caller: Caller) -> Outcome<TitleRequests> {
        self.my_title_requests(&caller).await
    }

    async fn request_title(&self, caller: Caller, body: TitleAsk) -> Outcome<TitleRequest> {
        self.ask_for_title(&caller, body).await
    }

    async fn get_my_streaming(&self, caller: Caller) -> Outcome<MyStreaming> {
        let (home, away) = self.saved_choices(caller.viewer()?).await?;
        let rules = PlayRules::of(&self.core.settings().await.map_err(problem)?);
        let is_away = !caller.origin.home;
        // The owner's limits hold whatever was chosen.
        let mut choice = if is_away { away.clone() } else { home.clone() }.within(&[rules.limits_for(is_away)]);
        choice.set = choice.set || choice != Choice::default();
        let limits = rules.remote_limits;
        let number = |n: u32| (n > 0).then(|| i64::from(n));
        Ok(MyStreaming {
            prefs: StreamingPrefs { home: Some(shown_choice(&home)), away: Some(shown_choice(&away)) },
            choice: shown_choice(&choice),
            away: is_away,
            away_limits: StreamingLimits { max_height: number(limits.max_height), max_kbps: number(limits.max_kbps) },
        }
        .into())
    }

    async fn set_my_streaming(&self, caller: Caller, body: StreamingPrefs) -> Outcome<StreamingPrefs> {
        let home = asked_choice(body.home, "/home")?;
        let away = asked_choice(body.away, "/away")?;
        let kept = format!("{};{}", home.short(), away.short());
        self.core.set_my_choice(caller.viewer()?, core::STREAMING, kept).await.map_err(problem)?;
        Ok(StreamingPrefs { home: Some(shown_choice(&home)), away: Some(shown_choice(&away)) }.into())
    }

    async fn get_my_whats_new(&self, caller: Caller) -> Outcome<WhatsNewChoice> {
        let kept = self.core.my_choice(caller.viewer()?, core::WHATS_NEW_HIDDEN).await.map_err(problem)?;
        Ok(WhatsNewChoice { hidden: kept.as_deref() == Some("1") }.into())
    }

    async fn set_my_whats_new(&self, caller: Caller, body: WhatsNewChoice) -> Outcome<WhatsNewChoice> {
        let value = if body.hidden { "1" } else { "0" };
        let saved = self.core.set_my_choice(caller.viewer()?, core::WHATS_NEW_HIDDEN, value.into()).await;
        saved.map_err(problem)?;
        Ok(body.into())
    }
}

/// The cap on what an account is sent, from what holds at home and away. 0 is no limit.
fn stream_cap(home: wms_play::plan::Limits, away: wms_play::plan::Limits) -> Option<MyStreamCap> {
    let number = |n: u32| (n > 0).then(|| i64::from(n));
    let tighter = (away.max_height, away.max_kbps) != (home.max_height, home.max_kbps);
    let away =
        tighter.then(|| MyAwayCap { max_height: number(away.max_height), max_bitrate_kbps: number(away.max_kbps) });
    let (max_height, max_bitrate_kbps) = (number(home.max_height), number(home.max_kbps));
    (max_height.is_some() || max_bitrate_kbps.is_some() || away.is_some()).then_some(MyStreamCap {
        max_height,
        max_bitrate_kbps,
        away,
    })
}
