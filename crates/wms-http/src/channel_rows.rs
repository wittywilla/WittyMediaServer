// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The rows of the pages about which builds modules get: a channel for all of them, and one module's own. Choosing one
//! asks first, and the question says what is installed and which modules go along.

use std::sync::OnceLock;

use witty_screens::{self as ws, PropsExt};
use wms_core::{Core, TaskState};
use wms_modules::{Channel, Channels, Followed, Modules, Newest, Offer, shown};
use wms_screens::{Ask, BoxFuture, Source};
use wms_words::{counted, isolate};

use crate::page_sources::{AGAIN_SEC, failed, joined, row};

/// The command that chooses the channel for modules without one of their own.
pub(crate) const FOR_ALL: &str = "modules.channel";
/// The command that chooses one module's.
pub(crate) const FOR_ONE: &str = "module.channel";

/// The most modules a question names.
const NAMED: usize = 6;

/// Answers both lists, for administrators only.
pub(crate) struct ChannelSources {
    core: Core,
    modules: OnceLock<Modules>,
}

impl ChannelSources {
    pub(crate) fn new(core: Core) -> ChannelSources {
        ChannelSources { core, modules: OnceLock::new() }
    }

    pub(crate) fn give_modules(&self, modules: Modules) {
        let _ = self.modules.set(modules);
    }

    async fn rows(&self, ask: &Ask, source: &ws::Props) -> Result<Vec<ws::Item>, ws::SourceError> {
        let Some(m) = self.modules.get().filter(|_| ask.viewer.is_admin()) else { return Ok(Vec::new()) };
        let all = m.channels().await.map_err(failed)?;
        if source.text("type") == "moduleChannels" {
            let mut rows = modules(all);
            if wms_modules::trusts_test_key() {
                let words =
                    "Modules signed with it count as this project's own. Use this build only to try modules out";
                rows.insert(0, row("test-key", "This build trusts a test key", words, "warning"));
            }
            return Ok(rows);
        }
        let module = source.id("item");
        if !module.is_empty() {
            let one = all.modules.iter().find(|m| m.id == module);
            return Ok(one.map(|m| for_one(m, all.default)).unwrap_or_default());
        }
        let offers = if all.modules.is_empty() { m.offers().await.map_err(failed)? } else { Vec::new() };
        Ok(for_all(&all, &offers))
    }
}

impl Source for ChannelSources {
    fn types(&self) -> &[&'static str] {
        &["moduleChannels", "channelChoices"]
    }

    fn own_words(&self) -> bool {
        true
    }

    fn items<'a>(
        &'a self,
        ask: &'a Ask,
        req: ws::SourceRequest,
    ) -> BoxFuture<'a, Result<ws::SourceResult, ws::SourceError>> {
        Box::pin(async move {
            let rows = self.rows(ask, &req.source).await?;
            // While modules are on their way the page asks again.
            let moving = !rows.is_empty()
                && self
                    .core
                    .tasks(&ask.viewer)
                    .await
                    .map_err(failed)?
                    .iter()
                    .any(|t| t.state == TaskState::Running && t.kind == crate::api::MODULE_TASK);
            let total = rows.len();
            let items: Vec<_> = rows.into_iter().skip(req.offset).take(req.limit).collect();
            Ok(ws::SourceResult {
                more: req.offset + items.len() < total,
                total,
                items,
                refresh_sec: if moving { AGAIN_SEC } else { 0 },
                ..ws::SourceResult::default()
            })
        })
    }
}

/// Every installed module with the channel it follows, and why it hasn't moved there, when it hasn't.
pub(crate) fn modules(all: Channels) -> Vec<ws::Item> {
    let one = |m: Followed| {
        let follows = match m.channel {
            Some(own) => format!("{}, its own choice", own.name()),
            None => format!("{}, as for all modules", m.follows.name()),
        };
        let kept = if m.pinned { "Kept at this version" } else { "" };
        let mut open = ws::Action::navigate(format!("/manage/channel/{}", m.id));
        open.present = "layer".into();
        let (badges, why) = match m.waiting {
            Some((_, wait)) => (vec!["Waiting".to_owned()], wait.words),
            None => (Vec::new(), String::new()),
        };
        ws::Item {
            badges,
            action: Some(open),
            ..row(
                format!("mod-{}", m.id),
                isolate(&m.name),
                joined([isolate(&shown(&m.version)), follows, kept.into(), why]),
                "plug",
            )
        }
    };
    all.modules.into_iter().map(one).collect()
}

/// A channel's row. `has` is the newest it has.
fn channel(c: Channel, has: String, chosen: bool, choose: Option<ws::Action>) -> ws::Item {
    let has = if has.is_empty() { "Nothing published yet".to_owned() } else { has };
    let going_on = if c.in_progress() { "Build in progress" } else { "" };
    ws::Item {
        badges: if chosen { vec!["Chosen".into()] } else { Vec::new() },
        action: choose,
        ..row(format!("channel-{c}"), c.name(), joined([has, going_on.into()]), "refresh")
    }
}

fn of(newest: &[Newest], c: Channel) -> Option<&Newest> {
    newest.iter().find(|n| n.channel == c)
}

/// The first few of these, then how many more there are.
fn listed(names: &[String]) -> String {
    let more = names.len().saturating_sub(NAMED);
    let mut out = names.iter().take(NAMED).cloned().collect::<Vec<_>>().join(", ");
    if more > 0 {
        out.push_str(&format!(" and {more} more"));
    }
    out
}

/// The five channels for all modules. `offers` is what the stores have, for a server without modules.
pub(crate) fn for_all(all: &Channels, offers: &[Offer]) -> Vec<ws::Item> {
    let has = |c: Channel| {
        let build = |name: &str, newest: &[Newest]| {
            of(newest, c)?.build.as_ref().map(|(version, _)| isolate(&format!("{name} {}", shown(version))))
        };
        let builds: Vec<String> = if all.modules.is_empty() {
            offers.iter().filter_map(|o| build(&o.name, &o.newest)).collect()
        } else {
            all.modules.iter().filter_map(|m| build(&m.name, &m.newest)).collect()
        };
        listed(&builds)
    };
    let one = |c: Channel| {
        let mut choose = ws::Action::command(FOR_ALL, "").with("channel", c.as_str());
        choose.confirm = question_for_all(all, c);
        // The server's own channel can still be chosen, which keeps it when the server's changes.
        let needless = all.chosen && all.default == c;
        channel(c, has(c), all.default == c, (!needless).then_some(choose))
    };
    Channel::ALL.into_iter().map(one).collect()
}

/// What is asked before the channel for all modules changes: how many follow it, and which of them move now.
fn question_for_all(all: &Channels, to: Channel) -> String {
    let name = to.name();
    if all.default == to {
        return format!("Keep all modules on {name}, whichever channel the server itself is on? Nothing is installed.");
    }
    let followers: Vec<&Followed> = all.modules.iter().filter(|m| m.channel.is_none() && !m.pinned).collect();
    if followers.is_empty() {
        return format!(
            "Use {name} for all modules? No installed module follows this choice now, so nothing is installed."
        );
    }
    let moves: Vec<String> = followers
        .iter()
        .filter_map(|m| {
            let goes = of(&m.newest, to)?.installs.as_ref()?;
            let older = if goes.older == Some(true) { " (an older version)" } else { "" };
            Some(format!("{} to {}{older}", isolate(&m.name), isolate(&goes.shown)))
        })
        .collect();
    let follow = counted(
        "{count} module follows this choice and changes with it.",
        "{count} modules follow this choice and change with it.",
        followers.len() as u64,
    );
    let stay = followers.len() - moves.len();
    let stays = counted(
        "{count} module stays at its version until there's a build it can go to.",
        "{count} modules stay at their version until there's a build they can go to.",
        stay as u64,
    );
    let installed = counted("{count} is installed now:", "{count} are installed now:", moves.len() as u64);
    let mut said = vec![format!("Use {name} for all modules?"), follow];
    if !moves.is_empty() {
        said.push(format!("{installed} {}.", listed(&moves)));
    }
    if stay > 0 {
        said.push(stays);
    }
    said.join(" ")
}

/// The choices for one module: following the one for all modules, then the five channels.
pub(crate) fn for_one(m: &Followed, default: Channel) -> Vec<ws::Item> {
    let choose = |to: Channel, own: bool| {
        let mut a = ws::Action::command(FOR_ONE, m.id.clone());
        if own {
            a = a.with("channel", to.as_str());
        }
        a.confirm = question_for_one(m, to, own);
        a
    };
    let follow = ws::Item {
        badges: if m.channel.is_none() { vec!["Chosen".into()] } else { Vec::new() },
        action: m.channel.is_some().then(|| choose(default, false)),
        ..row("channel-default", "As for all modules", format!("{} now", default.name()), "refresh")
    };
    let one = |c: Channel| {
        let has = of(&m.newest, c).and_then(|n| n.build.as_ref()).map(|(v, _)| isolate(&shown(v))).unwrap_or_default();
        let chosen = m.channel == Some(c);
        channel(c, has, chosen, (!chosen).then(|| choose(c, true)))
    };
    std::iter::once(follow).chain(Channel::ALL.into_iter().map(one)).collect()
}

fn question_for_one(m: &Followed, to: Channel, own: bool) -> String {
    let (name, now) = (isolate(&m.name), isolate(&shown(&m.version)));
    let ask = if own {
        format!("Put {name} on {}?", to.name())
    } else {
        format!("Let {name} follow the channel for all modules, {}?", to.name())
    };
    let then = match of(&m.newest, to).and_then(|n| n.installs.as_ref()) {
        _ if m.follows == to => format!("It stays at {now}."),
        Some(goes) if goes.older == Some(true) => {
            format!("{} is installed in place of {now}, which is newer.", isolate(&goes.shown))
        }
        Some(goes) => format!("{} is installed in place of {now}.", isolate(&goes.shown)),
        None => format!("It stays at {now} until there's a build it can go to."),
    };
    format!("{ask} {then}")
}

/// What is said once a channel is chosen: the modules a task moves now, or why `about` waits.
pub(crate) fn outcome(moving: Option<&str>, waiting: Option<&str>) -> String {
    match (moving, waiting) {
        (Some(title), _) => title.to_owned(),
        (None, Some(why)) => format!("The channel is chosen. {why}"),
        (None, None) => "The channel is chosen".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use wms_modules::Installs;

    fn module(name: &str, own: Option<Channel>, pinned: bool, goes: Option<(&str, bool)>) -> Followed {
        let newest = |channel| Newest {
            channel,
            build: goes.filter(|_| channel == Channel::Testing).map(|(v, _)| (v.to_owned(), String::new())),
            installs: goes.filter(|_| channel == Channel::Testing).map(|(v, older)| Installs {
                channel,
                version: v.to_owned(),
                shown: shown(v),
                older: Some(older),
            }),
        };
        Followed {
            id: name.to_lowercase(),
            name: name.to_owned(),
            version: "1.2.0".to_owned(),
            channel: own,
            follows: own.unwrap_or(Channel::Alpha),
            pinned,
            newest: Channel::ALL.into_iter().map(newest).collect(),
            waiting: None,
        }
    }

    fn confirm(rows: &[ws::Item], id: &str) -> String {
        let row = rows.iter().find(|r| r.id == id).unwrap();
        wms_words::plain(&row.action.as_ref().unwrap().confirm).into_owned()
    }

    #[test]
    fn the_question_says_which_modules_go_along() {
        let build = "2026.12.22-testing.1";
        let all = Channels {
            default: Channel::Alpha,
            chosen: true,
            modules: vec![
                module("Kites", None, false, Some((build, false))),
                module("Bells", None, false, Some(("1.1.0", true))),
                module("Lamps", None, false, None),
                module("Own", Some(Channel::Beta), false, Some((build, false))),
                module("Kept", None, true, Some((build, false))),
            ],
        };
        let rows = for_all(&all, &[]);
        let ids: Vec<_> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["channel-nightly", "channel-testing", "channel-alpha", "channel-beta", "channel-stable"]);
        assert_eq!(
            confirm(&rows, "channel-testing"),
            "Use Testing for all modules? 3 modules follow this choice and change with it. 2 are installed now: Kites \
             to Testing 2026.12.22.1, Bells to 1.1.0 (an older version). 1 module stays at its version until there's a \
             build it can go to."
        );
        assert!(rows[2].action.is_none() && rows[2].badges == ["Chosen"], "it is the one already");
        assert_eq!(rows[0].subtitle, "Nothing published yet \u{b7} Build in progress");
    }

    #[test]
    fn one_modules_choices_come_with_following_all() {
        let m = module("Bells", Some(Channel::Alpha), false, Some(("1.1.0", true)));
        let rows = for_one(&m, Channel::Alpha);
        assert_eq!(rows.len(), 6);
        assert_eq!(
            confirm(&rows, "channel-default"),
            "Let Bells follow the channel for all modules, Alpha? It stays at 1.2.0."
        );
        assert_eq!(
            confirm(&rows, "channel-testing"),
            "Put Bells on Testing? 1.1.0 is installed in place of 1.2.0, which is newer."
        );
        let none = "Put Bells on Nightly? It stays at 1.2.0 until there's a build it can go to.";
        assert_eq!(confirm(&rows, "channel-nightly"), none);
    }
}
