// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A profile with limits asks a parent for one title, and the parent answers, on a page or with one press on the
//! notification. The asker is told only how its request stands, never whether there is such a title.

use std::time::Duration;

use http::StatusCode;
use wms_api::{Outcome, Problem};
use wms_core::{Standing, TitleAnswer, TitleAsked};
use wms_library as lib;
use wms_notify as notify;
use wms_words::isolate;

use super::*;
use crate::{App, Caller};

/// How many titles a parent is shown that the words may mean.
const MATCHES: u32 = 8;

/// What a notification asks, kept with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Asks {
    /// More time today: whose, and how many minutes.
    Time { account: i64, minutes: u16 },
    /// A title: whose request, which, and the title it plainly means, if one does, and whether that is a show.
    Title { account: i64, request: i64, item: Option<(i64, bool)> },
}

impl Asks {
    pub(super) fn word(self) -> String {
        match self {
            Asks::Time { account, minutes } => format!("time {account} {minutes}"),
            Asks::Title { account, request, item: None } => format!("title {account} {request}"),
            Asks::Title { account, request, item: Some((item, show)) } => {
                format!("title {account} {request} {item} {}", if show { "show" } else { "one" })
            }
        }
    }

    pub(super) fn parse(word: &str) -> Option<Asks> {
        let parts: Vec<&str> = word.split(' ').collect();
        let id = |s: &str| s.parse::<i64>().ok();
        match parts[..] {
            ["time", account, minutes] => Some(Asks::Time { account: id(account)?, minutes: minutes.parse().ok()? }),
            ["title", account, request] => {
                Some(Asks::Title { account: id(account)?, request: id(request)?, item: None })
            }
            ["title", account, request, item, what @ ("show" | "one")] => Some(Asks::Title {
                account: id(account)?,
                request: id(request)?,
                item: Some((id(item)?, what == "show")),
            }),
            _ => None,
        }
    }
}

/// The page where a parent answers what a profile asked for.
pub(super) fn page_of(account: i64) -> String {
    format!("/page/profiles%2F{account}%2Fasked")
}

/// A request as its asker, and whoever looks after them, sees it.
pub(super) fn request(t: &TitleAsked, now: i64) -> TitleRequest {
    let standing = t.standing(now);
    let yes = standing == Standing::Yes;
    TitleRequest {
        id: t.id.to_string(),
        words: t.words.clone(),
        asked_at: when(t.at),
        ends_at: when(t.ends),
        state: match standing {
            Standing::Waiting => TitleRequestState::Waiting,
            Standing::Yes => TitleRequestState::Yes,
            Standing::No => TitleRequestState::No,
            Standing::Ended => TitleRequestState::Ended,
        },
        item_id: t.item.filter(|_| yes).map(|i| i.to_string()),
        once: yes.then_some(t.once),
        until: yes.then(|| when(t.until)),
    }
}

/// What can be given by itself: a season or a song goes by what it is in.
const GIVEN: [lib::ItemKind; 6] = [
    lib::ItemKind::Movie,
    lib::ItemKind::Show,
    lib::ItemKind::Episode,
    lib::ItemKind::Video,
    lib::ItemKind::Book,
    lib::ItemKind::Comic,
];

fn shown_match(i: &lib::Item) -> AskedMatch {
    AskedMatch {
        id: i.id.to_string(),
        title: i.title.clone(),
        kind: items::kind(i.kind),
        year: i.year.and_then(|y| i32::try_from(y).ok()),
        rating: i.content_rating.clone().filter(|r| !r.is_empty()),
        only_today: i.kind == lib::ItemKind::Show,
    }
}

impl App {
    /// The titles a request may mean, as a parent sees them, the likeliest first; and whether the first is plainly it.
    async fn meant(&self, parent: &core::Viewer, t: &TitleAsked) -> (Vec<lib::Item>, bool) {
        let mut found = Vec::new();
        if let Some(id) = t.meant
            && let Ok(item) = self.library.item(parent, id).await
            && GIVEN.contains(&item.kind)
        {
            found.push(item);
        }
        let named = found.len();
        let query = lib::Query {
            search: Some(t.words.clone()),
            kinds: GIVEN.to_vec(),
            limit: Some(MATCHES),
            ..lib::Query::default()
        };
        match self.library.items(parent, query).await {
            Ok(page) => found.extend(page.items.into_iter().filter(|i| Some(i.id) != t.meant)),
            Err(error) => tracing::warn!(%error, "the titles a request may mean couldn't be looked up"),
        }
        let exact = |i: &lib::Item| i.title.to_lowercase() == t.words.to_lowercase();
        // One of just that name comes first, and is plainly it when it is the only one.
        found[named..].sort_by_key(|i| !exact(i));
        let plain = named == 1 || found.iter().filter(|i| exact(i)).count() == 1;
        found.truncate(MATCHES as usize);
        (found, plain)
    }

    pub(super) async fn ask_for_title(&self, caller: &Caller, body: TitleAsk) -> Outcome<TitleRequest> {
        let viewer = caller.viewer()?;
        let meant = body.item_id.as_deref().and_then(|id| id.parse().ok());
        let (asked, told) = self.core.request_title(viewer, &body.words, meant).await.map_err(problem)?;
        self.tell_of_title_asked(viewer, &asked, &told).await;
        let (_, now) = self.core.titles_asked(viewer, viewer.account.id).await.map_err(problem)?;
        Ok(request(&asked, now).into())
    }

    pub(super) async fn my_title_requests(&self, caller: &Caller) -> Outcome<TitleRequests> {
        let viewer = caller.viewer()?;
        let (all, now) = self.core.titles_asked(viewer, viewer.account.id).await.map_err(problem)?;
        Ok(TitleRequests { requests: all.iter().map(|t| request(t, now)).collect() }.into())
    }

    pub(super) async fn title_requests_of(&self, caller: &Caller, account: i64) -> Outcome<AskedTitles> {
        let viewer = caller.viewer()?;
        let (all, now) = self.core.titles_asked(viewer, account).await.map_err(problem)?;
        let mut requests = Vec::with_capacity(all.len());
        for t in &all {
            let standing = t.standing(now);
            let matches = if standing == Standing::Waiting { self.meant(viewer, t).await.0 } else { Vec::new() };
            let given = match t.item.filter(|_| standing == Standing::Yes) {
                Some(id) => self.library.item(viewer, id).await.ok(),
                None => None,
            };
            requests.push(AskedTitle {
                request: request(t, now),
                given: given.as_ref().map(shown_match),
                matches: matches.iter().map(shown_match).collect(),
            });
        }
        Ok(AskedTitles { requests }.into())
    }

    pub(super) async fn answer_title_of(
        &self,
        caller: &Caller,
        account: i64,
        id: i64,
        answer: &str,
        item: Option<i64>,
    ) -> Outcome<TitleRequest> {
        let viewer = caller.viewer()?;
        // Whose it is comes before anything about the title.
        let (_, now) = self.core.titles_asked(viewer, account).await.map_err(problem)?;
        let wrong = |field: &str, words: &str| {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right").wrong(field, words)
        };
        let mut title = None;
        let answer = match answer {
            "no" => TitleAnswer::No,
            "once" | "today" => {
                let item = item.ok_or_else(|| wrong("/itemId", "Choose which title."))?;
                let found = self.library.item(viewer, item).await.map_err(library_problem)?;
                if !GIVEN.contains(&found.kind) {
                    return Err(wrong("/itemId", "This can't be given by itself."));
                }
                let show = found.kind == lib::ItemKind::Show;
                if show && answer == "once" {
                    return Err(wrong("/answer", "A whole show is given for today, not for one viewing."));
                }
                self.can_be_lent(account, item, show).await?;
                title = Some(found.title);
                if answer == "once" { TitleAnswer::Once(item) } else { TitleAnswer::Today { item, show } }
            }
            _ => return Err(wrong("/answer", "Answer no, once or today.")),
        };
        let answered = self.core.answer_title(viewer, account, id, answer).await.map_err(problem)?;
        self.tell_of_title_answer(&answered, title.as_deref()).await;
        Ok(request(&answered, now).into())
    }

    /// Whether lending would open it: something else may keep the profile from it, such as games being off.
    async fn can_be_lent(&self, account: i64, item: i64, show: bool) -> Result<(), Problem> {
        let (_, mut limits) = self.core.account_for_server(account).await.map_err(problem)?;
        if show {
            limits.lent.shows.insert(item)
        } else {
            limits.lent.items.insert(item)
        };
        if self.library.allowed(&limits, vec![item]).await.map_err(library_problem)?.contains(&true) {
            return Ok(());
        }
        Err(Problem::new(StatusCode::CONFLICT, "conflict", "That can't be done now")
            .detail("This kind of title is turned off for the profile."))
    }

    /// Answers what a notification asks, by the same rules as its page.
    pub(super) async fn answer_note(&self, caller: &Caller, note: &notify::Note, answer: &str) -> Result<(), Problem> {
        let unknown = || Problem::not_found().detail("This notification asks nothing.");
        match (Asks::parse(&note.asks).ok_or_else(unknown)?, answer) {
            (Asks::Time { account, minutes }, "yes") => {
                let viewer = caller.viewer()?;
                self.core.claim_time(viewer, account, minutes).await.map_err(problem)?;
                self.core.give_extra_time(viewer, account, minutes).await.map_err(problem)?;
                self.tell_of_time_answer(account, minutes).await;
            }
            (Asks::Time { account, .. }, "no") => {
                self.core.refuse_time(caller.viewer()?, account).await.map_err(problem)?;
                self.tell_of_time_answer(account, 0).await;
            }
            (Asks::Title { account, request, item }, "no" | "once" | "today") => {
                self.answer_title_of(caller, account, request, answer, item.map(|(id, _)| id)).await?;
            }
            _ => return Err(unknown()),
        }
        Ok(())
    }

    /// Tells whoever looks after a profile that it asks for a title.
    async fn tell_of_title_asked(&self, by: &core::Viewer, asked: &TitleAsked, to: &[i64]) {
        let (Some(service), Some(first)) = (self.notify.as_ref(), to.first()) else { return };
        // Looked up as one of them sees it: every one of them is without limits.
        let parent = match self.core.viewer_for(*first).await {
            Ok(Some(parent)) => parent,
            Ok(None) => return,
            Err(error) => {
                tracing::warn!(%error, "nobody was told that a profile asks for a title");
                return;
            }
        };
        let (found, plain) = self.meant(&parent, asked).await;
        let meant = found.first().filter(|_| plain);
        let name = isolate(by.account.shown_name());
        let title = format!("{name} asks for \"{}\"", isolate(&asked.words));
        let mut note = notify::Note::new(notify::Kind::Requests, title);
        note.body = match meant {
            Some(i) => {
                let called = i.year.map_or_else(|| i.title.clone(), |year| format!("{} ({year})", i.title));
                match i.content_rating.as_deref().filter(|r| !r.is_empty()) {
                    Some(rating) => format!("{} is rated {}.", isolate(&called), isolate(rating)),
                    None => format!("{} has no age rating.", isolate(&called)),
                }
            }
            None => "Open this to choose which title is meant.".into(),
        };
        note.link = page_of(by.account.id);
        note.item = meant.map_or(0, |i| i.id);
        note.urgent = true;
        note.expires = asked.ends;
        let item = meant.map(|i| (i.id, i.kind == lib::ItemKind::Show));
        note.asks = Asks::Title { account: by.account.id, request: asked.id, item }.word();
        if let Err(error) = service.notes().send(to, note, &format!("title-asked:{}:", asked.id)).await {
            tracing::warn!(cat = "notify", %error, "nobody was told that a profile asks for a title");
        }
    }

    /// Tells a profile what came of asking for a title, and takes the question back from whoever hasn't answered it.
    async fn tell_of_title_answer(&self, answered: &TitleAsked, title: Option<&str>) {
        let Some(service) = &self.notify else { return };
        let taken_back = answered.answer == Some(true) && title.is_none();
        let words = isolate(&answered.words);
        let mut note = notify::Note::new(
            notify::Kind::Requests,
            match title {
                Some(title) => format!("You can open {}", isolate(title)),
                None if taken_back => format!("\"{words}\" is over for now"),
                None => format!("Not now: \"{words}\""),
            },
        );
        note.body = match title {
            Some(_) if answered.once => "For this once. Start it within a day.".into(),
            Some(_) => "For today.".into(),
            None => "The answer to what you asked for.".into(),
        };
        if let Some(item) = answered.item.filter(|_| title.is_some()) {
            note.link = if answered.show { format!("/show/{item}") } else { format!("/item/{item}") };
            note.item = item;
        }
        note.urgent = true;
        let at = jiff::Timestamp::now().as_second();
        note.expires = if title.is_some() { answered.until } else { at + 6 * 3600 };
        let told = async {
            // The question has no other wording: gone for everyone who was asked.
            service.notes().restate(&format!("title-asked:{}:", answered.id), "", None).await?;
            service.notes().send(&[answered.account], note, &format!("title-answer:{}:{at}", answered.id)).await
        };
        if let Err(error) = told.await {
            tracing::warn!(cat = "notify", %error, "a profile wasn't told the answer about a title");
        }
    }

    /// Whether a title is open to someone only because it is lent for a while: the request that lent it. For one
    /// viewing, this is where that viewing begins.
    pub(super) async fn begin_lent(
        &self,
        viewer: &core::Viewer,
        item: i64,
        length: Option<Duration>,
    ) -> Result<Option<i64>, Problem> {
        if viewer.limits.lent.is_empty() {
            return Ok(None);
        }
        let otherwise = viewer.limits.without_lent();
        if self.library.allowed(&otherwise, vec![item]).await.map_err(library_problem)?.contains(&true) {
            return Ok(None);
        }
        for t in self.core.lendings(viewer.account.id).await.map_err(problem)? {
            let mut only = core::Limits { libraries: Some(Default::default()), ..core::Limits::default() };
            let Some(id) = t.item else { continue };
            if t.show {
                only.lent.shows.insert(id)
            } else {
                only.lent.items.insert(id)
            };
            if self.library.allowed(&only, vec![item]).await.map_err(library_problem)?.contains(&true)
                && self.core.play_lent(t.account, t.id, length).await.map_err(problem)?
            {
                return Ok(Some(t.id));
            }
        }
        Err(Problem::not_found())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_notification_asks_reads_back() {
        for asks in [
            Asks::Time { account: 4, minutes: 30 },
            Asks::Title { account: 4, request: 9, item: None },
            Asks::Title { account: 4, request: 9, item: Some((77, true)) },
            Asks::Title { account: 4, request: 9, item: Some((77, false)) },
        ] {
            assert_eq!(Asks::parse(&asks.word()), Some(asks));
        }
        for other in ["", "time 4", "title 4 x", "title 4 9 77", "title 4 9 77 all"] {
            assert_eq!(Asks::parse(other), None, "{other}");
        }
    }
}
