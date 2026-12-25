// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the buttons of the server's pages do. Each command goes through the same operation the API has for it, so what a
//! person may do is decided in one place, and each is held to that operation's own rule about who may use it.

use http::StatusCode;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use witty_client_api::types::{
    AddToQueueQuery, CanvasRequest, CategoryArrangement, CategoryChange, CollectionInput, CollectionKind,
    CollectionRule, CollectionTitles, CommandRequest, CommentInput, DefaultModuleChannel, ForgetRecentSearchesQuery,
    ForgetRequest, HouseVote, IntroRequest, LibraryInput, MatchChoice, ModuleChannelChoice, PreferencesChange,
    QueueAdd, QueuePlace, Reaction, ScanMode, ScanRequest, SettingsChange, SubscribeInput,
};
use witty_client_api::{Invalid, Validate};
use witty_screens as ws;
use wms_api::{
    Operation, Problem,
    server::{
        AccountsApi, ActivityApi, ArtworkCheckApi, BrowseApi, CollectionsApi, CommentsApi, CreatorsApi, HouseApi,
        ItemsApi, LibrariesApi, MetaApi, PlaybackApi, QueueApi, SettingsApi, StoreApi,
    },
};
use wms_core::Viewer;
use wms_library::{NewWish, PlayAll, SongView, Wished};
use wms_words::{counted, isolate};

use super::module_confirm::Given;
use super::{number, problem};
use crate::{App, Caller, channel_rows};

/// A command's words, with what a form sent.
struct Said<'a> {
    item: &'a str,
    params: &'a Map<String, Value>,
}

impl Said<'_> {
    /// A parameter as text; a number is one too.
    fn text(&self, key: &str) -> String {
        match self.params.get(key) {
            Some(Value::String(s)) => s.trim().to_owned(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        }
    }

    /// What a form or a control that saves by itself sent under this name; a switch as `true` or `false`.
    fn chosen(&self, key: &str) -> String {
        let own = self.params.get(key).or_else(|| self.params.get("values").and_then(|all| all.get(key)));
        match own {
            Some(Value::String(s)) => s.trim().to_owned(),
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::Bool(on)) => on.to_string(),
            _ => String::new(),
        }
    }

    /// The title it is about. A show may be named `show-12`.
    fn title(&self) -> Result<String, Problem> {
        let id = self.item.strip_prefix("show-").unwrap_or(self.item);
        Ok(number(id)?.to_string())
    }

    /// The title as the lists take it.
    fn titles(&self) -> Result<CollectionTitles, Problem> {
        Ok(CollectionTitles { items: Some(vec![self.title()?]), shows: None })
    }
}

/// The page again, and a short note.
fn done(message: &str) -> Value {
    json!({"refresh": true, "message": message, "tone": "success"})
}

/// What the router checks of a request's body before the operation sees it.
fn checked<T: Validate>(body: T) -> Result<T, Problem> {
    body.validate("").map_err(Problem::from)?;
    Ok(body)
}

/// A form's answer: what is wrong with one of its fields is shown at that field's control.
fn at_control<T>(
    result: Result<T, Problem>,
    controls: &[(&str, &str)],
    then: impl FnOnce(T) -> Value,
) -> Result<Value, Problem> {
    match result {
        Ok(value) => Ok(then(value)),
        Err(p) => {
            let control = p.wrong_field().and_then(|(field, why)| {
                let field = field.trim_start_matches('/');
                let (_, control) = controls.iter().find(|(name, _)| field.starts_with(name))?;
                // A whole rule's field keeps its own name.
                let control = control.strip_suffix('*').map_or_else(
                    || (*control).to_owned(),
                    |start| format!("{start}{}", field.rsplit('/').next().unwrap_or_default()),
                );
                Some((control, said_plainly(why)))
            });
            match control {
                Some((control, why)) => Ok(json!({"errors": {control: why}})),
                None => Err(p),
            }
        }
    }
}

/// The contract's words name the field ("`name` must not be empty"), which its control does already.
fn said_plainly(why: &str) -> String {
    let rest = why.strip_prefix('`').and_then(|w| w.split_once("` ")).map_or(why, |(_, rest)| rest);
    let mut letters = rest.trim_end_matches('.').chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    format!("{first}{}.", letters.as_str())
}

/// What a smart playlist's form sends of its rule: `rule.<key>` for each control, or a `rule` object holding the same.
/// Ticks come as lists, one for each list they are drawn in (`rule.genres.0`, `rule.genres.1`), and are put together.
fn sent_rule(params: &Map<String, Value>) -> Value {
    let whole = params.get("rule").and_then(Value::as_object).into_iter().flatten().map(|(k, v)| (k.as_str(), v));
    let named = params.iter().filter_map(|(k, v)| Some((k.strip_prefix("rule.")?, v)));
    let mut rule = Map::new();
    for (key, value) in whole.chain(named) {
        let key = key.split_once('.').map_or(key, |(key, _)| key);
        match (rule.get_mut(key), value) {
            (Some(Value::Array(all)), Value::Array(more)) => all.extend(more.iter().cloned()),
            _ => {
                rule.insert(key.to_owned(), value.clone());
            }
        }
    }
    Value::Object(rule)
}

/// A smart playlist's rule as a form sends it: a field left empty asks nothing, and a number may come as text.
fn rule(sent: Option<&Value>) -> Result<CollectionRule, Problem> {
    const NUMBERS: [&str; 5] = ["yearFrom", "yearTo", "ratingMin", "addedWithinDays", "limit"];
    let mut kept = Map::new();
    for (key, value) in sent.and_then(Value::as_object).into_iter().flatten() {
        let value = match value {
            Value::Null => continue,
            Value::String(s) if s.trim().is_empty() => continue,
            Value::Array(list) if list.is_empty() => continue,
            Value::String(s) if NUMBERS.contains(&key.as_str()) => {
                let wrong = || Problem::from(Invalid::new(&format!("/rule/{key}"), "Give a number."));
                match s.trim().parse::<i64>() {
                    Ok(whole) => whole.into(),
                    Err(_) => s.trim().parse::<f64>().ok().filter(|n| n.is_finite()).ok_or_else(wrong)?.into(),
                }
            }
            other => other.clone(),
        };
        kept.insert(key.clone(), value);
    }
    typed(Value::Object(kept), "/rule")
}

/// A form's value as one of the contract's types.
fn typed<T: DeserializeOwned>(value: Value, at: &str) -> Result<T, Problem> {
    serde_json::from_value(value).map_err(|_| Problem::from(Invalid::new(at, "That can't be used here.")))
}

/// The commands that do what an operation of the API does.
const SAME_AS: [(&str, &str); 48] = [
    ("podcast.follow", "followPodcast"),
    ("podcast.refresh", "refreshPodcast"),
    ("podcast.keep", "changePodcast"),
    ("podcast.unfollow", "unfollowPodcast"),
    ("episode.keep", "keepEpisode"),
    ("episode.drop", "dropEpisode"),
    ("canvas.make", "makeCanvas"),
    ("canvas.remove", "deleteCanvas"),
    ("house.add", "addToHouseList"),
    ("house.remove", "removeFromHouseList"),
    ("house.vote", "voteOnHouseList"),
    ("house.unvote", "voteOnHouseList"),
    ("house.clearWatched", "clearWatchedFromHouseList"),
    ("watched.set", "setWatched"),
    ("watched.clear", "clearWatched"),
    ("watchLater.add", "addToWatchLater"),
    ("watchLater.remove", "removeFromWatchLater"),
    ("queue.next", "addToQueue"),
    ("queue.add", "addToQueue"),
    ("queue.play", "startQueue"),
    ("collection.add", "addToCollection"),
    ("collection.remove", "removeFromCollection"),
    ("collection.create", "createCollection"),
    ("collection.createSmart", "createCollection"),
    ("creator.subscribe", "subscribeToCreator"),
    ("comment.add", "addComment"),
    ("comment.delete", "deleteComment"),
    ("library.scan", "startScan"),
    ("library.rescan", "startScan"),
    ("library.checkArtwork", "checkLibraryArtwork"),
    ("library.forgetMetadata", "forgetLibraryMetadata"),
    ("libraries.forgetMetadata", "forgetAllMetadata"),
    ("library.create", "createLibrary"),
    ("category.save", "arrangeCategories"),
    ("categories.reset", "resetCategories"),
    ("meta.match", "matchTitle"),
    ("meta.unmatch", "unmatchTitle"),
    ("session.end", "deleteSession"),
    ("task.cancel", "cancelTask"),
    ("search.forgetRecent", "forgetRecentSearches"),
    ("history.clear", "clearWatchHistory"),
    ("interface.save", "changeMyPreferences"),
    ("continue.leave", "leaveContinueWatching"),
    ("song.like", "setReaction"),
    ("song.unlike", "setReaction"),
    (channel_rows::FOR_ALL, "setDefaultModuleChannel"),
    (channel_rows::FOR_ONE, "setModuleChannel"),
    ("intros.find", "detectIntros"),
];

/// The catalogue's commands that an app carries out by itself.
pub(super) const IN_THE_APP: [&str; 5] =
    ["selectTab", "control.open", "rewind.open", "controller.remap", "section.retry"];

/// What is answered when one of [`IN_THE_APP`] is sent to the server.
pub(super) fn in_the_app(op: &str) -> Problem {
    Problem::new(http::StatusCode::BAD_REQUEST, "in_the_app", "The app does this itself")
        .detail(format!("{op} isn't sent to the server. For a tab, ask for the page with that tab in params."))
}

/// The operation a command does the work of.
fn operation_of(op: &str) -> Option<&'static Operation> {
    let (_, id) = SAME_AS.iter().find(|(command, _)| *command == op)?;
    wms_api::server::OPERATIONS.iter().find(|o| o.id == *id)
}

impl App {
    /// Runs one of the server's own commands, answering WittyScreens' Answer.
    pub(super) async fn server_command(
        &self,
        caller: &Caller,
        op: &str,
        body: &CommandRequest,
    ) -> Result<Value, Problem> {
        let viewer = caller.viewer()?;
        let none = Map::new();
        let said =
            Said { item: body.item.as_deref().unwrap_or_default(), params: body.params.as_ref().unwrap_or(&none) };
        let me = caller.clone();
        if let Some(operation) = operation_of(op) {
            crate::may_use(operation.auth, Some(viewer))?;
        }
        match op {
            "refresh" => Ok(json!({"refresh": true})),
            "watched.set" => {
                self.set_watched(me, said.title()?).await?;
                Ok(done("Marked as watched"))
            }
            "watched.clear" => {
                self.clear_watched(me, said.title()?).await?;
                Ok(done("Marked as unwatched"))
            }
            "continue.leave" => {
                self.leave_continue_watching(me, said.title()?).await?;
                Ok(done("Taken out. It comes back when you play it again."))
            }
            "room.pick" | "room.leave" | "room.none" | "room.hold" | "room.back" | "room.delete" => {
                self.room_command(me, op, &said).await
            }
            "calendar.make" | "calendar.end" | "missing.hush" | "missing.tell" | "missing.skip" | "missing.collect" => {
                self.coming_command(me, op, &said).await
            }
            "wish.ask" | "wish.drop" | "wish.answer" | "wish.allow" => self.wish_command(me, op, &said).await,
            "podcast.follow" | "podcast.refresh" | "podcast.keep" | "podcast.unfollow" | "episode.keep"
            | "episode.drop" => {
                let done = self.podcast_command(&me, op, said.item, |key| said.chosen(key)).await;
                at_control(done, &[("url", "url"), ("keep", "keep")], |answer| answer)
            }
            "note.send" | "note.dismiss" => self.note_command(viewer, op, &said).await,
            "disc.keep" => {
                let item = number(&said.title()?)?;
                let (place, to) = (said.text("place"), said.text("lentTo"));
                let kept = self.library.keep_disc_place(viewer, item, &place, &to).await;
                at_control(
                    kept.map_err(super::library_problem),
                    &[("place", "place"), ("lentTo", "lentTo")],
                    |()| json!({"refresh": true, "message": "Saved", "tone": "success"}),
                )
            }
            "morning.keep" => self.morning_command(viewer, &said).await,
            "song.like" | "song.unlike" => {
                let value = i32::from(op == "song.like");
                self.set_reaction(me, said.title()?, checked(Reaction { value })?).await?;
                Ok(done(if value == 1 { "Liked" } else { "No longer liked" }))
            }
            "sofa.play" | "sofa.chance" | "sofa.seen" => self.sofa_command(viewer, op, &said).await,
            "house.add" => {
                self.add_to_house_list(me, said.title()?).await?;
                Ok(done("Added to the house's list"))
            }
            "house.remove" => {
                self.remove_from_house_list(me, said.title()?).await?;
                Ok(done("Taken off the list"))
            }
            "house.vote" | "house.unvote" => {
                let on = op == "house.vote";
                self.vote_on_house_list(me, said.title()?, HouseVote { on }).await?;
                Ok(done(if on { "Your vote is in" } else { "Your vote is taken back" }))
            }
            "house.clearWatched" => {
                self.clear_watched_from_house_list(me).await?;
                Ok(done("The watched ones are cleared"))
            }
            "watchLater.add" => {
                self.add_to_watch_later(me, said.titles()?).await?;
                Ok(done("Added to Watch later"))
            }
            "watchLater.remove" => {
                self.remove_from_watch_later(me, said.titles()?).await?;
                Ok(done("Removed from Watch later"))
            }
            "queue.next" | "queue.add" => {
                let at = if op == "queue.next" { QueuePlace::Next } else { QueuePlace::End };
                let body = QueueAdd { items: vec![said.title()?], at };
                self.add_to_queue(me, AddToQueueQuery::default(), body).await?;
                let message = if op == "queue.next" { "Plays next" } else { "Added to the queue" };
                Ok(json!({"message": message, "tone": "success"}))
            }
            "queue.play" => {
                let what = match song_view(&said.text("view")) {
                    Some(view) => PlayAll::Songs(number(said.item)?, view),
                    None => play_all(&body.screen, said.item)?,
                };
                let shuffle = said.params.get("shuffle").and_then(Value::as_bool).unwrap_or(false);
                let queue = self.library.queue_play_all(viewer, what, shuffle).await.map_err(super::library_problem)?;
                let first = queue.items.iter().find(|e| Some(e.entry_id) == queue.current);
                let first = first.ok_or_else(Problem::not_found)?;
                Ok(json!({"go": ws::Action::play(first.item_id.to_string())}))
            }
            "canvas.make" => {
                self.make_canvas(me, said.item.to_owned(), CanvasRequest::default()).await?;
                Ok(done("Making the canvas"))
            }
            "canvas.remove" => {
                self.delete_canvas(me, said.item.to_owned()).await?;
                Ok(done("The canvas is removed"))
            }
            "collection.add" => {
                self.add_to_collection(me, said.text("collection"), said.titles()?).await?;
                Ok(done("Added to the list"))
            }
            "collection.remove" => {
                self.remove_from_collection(me, said.text("collection"), said.titles()?).await?;
                Ok(done("Taken off the list"))
            }
            "collection.create" => {
                let made = self.make_list(me, said.text("name"), None).await;
                at_control(made, &[("name", "name")], |()| done("The list is made"))
            }
            "collection.createSmart" => {
                let made = match rule(Some(&sent_rule(said.params))) {
                    Ok(rule) => self.make_list(me, said.text("name"), Some(rule)).await,
                    Err(wrong) => Err(wrong),
                };
                let controls = [("name", "name"), ("rule/genres", "rule.genres.0"), ("rule/", "rule.*")];
                at_control(made, &controls, |()| done("The playlist is made"))
            }
            "creator.subscribe" => {
                let on = said.params.get("on").and_then(Value::as_bool).unwrap_or(true);
                self.subscribe_to_creator(me, said.item.to_owned(), SubscribeInput { on }).await?;
                Ok(done(if on { "Subscribed" } else { "No longer subscribed" }))
            }
            "comment.add" => {
                let made = async {
                    let comment = checked(CommentInput { body: said.text("text"), parent_id: None })?;
                    self.add_comment(me, said.title()?, comment).await
                };
                at_control(made.await, &[("body", "text")], |_| done("Posted"))
            }
            "comment.delete" => {
                self.delete_comment(me, said.item.to_owned()).await?;
                Ok(done("Deleted"))
            }
            "library.scan" | "library.rescan" => {
                let mode = if op == "library.scan" { ScanMode::Changes } else { ScanMode::Full };
                self.start_scan(me, said.item.to_owned(), ScanRequest { mode: Some(mode) }).await?;
                Ok(done("The scan has started"))
            }
            "library.checkArtwork" => {
                self.check_library_artwork(me, said.item.to_owned()).await?;
                Ok(done("The artwork is being checked"))
            }
            "intros.find" => {
                self.detect_intros(me, said.title()?, IntroRequest { season: None }).await?;
                Ok(done("Listening for intros and credits"))
            }
            "library.forgetMetadata" => {
                self.forget_library_metadata(me, said.item.to_owned(), forget_all()).await?;
                Ok(done("The downloaded details are removed, and the library is scanned again"))
            }
            "libraries.forgetMetadata" => {
                self.forget_all_metadata(me, forget_all()).await?;
                Ok(done("The downloaded details are removed, and every library is scanned again"))
            }
            "library.create" => {
                let made = async {
                    let library = checked(LibraryInput {
                        name: said.text("name"),
                        kind: typed(said.text("type").into(), "/kind")?,
                        folders: vec![said.text("path")],
                    })?;
                    self.create_library(me, library).await
                };
                let controls = [("name", "name"), ("kind", "type"), ("folders", "path")];
                at_control(made.await, &controls, |_| done("The library is added, and its scan has started"))
            }
            "category.save" => {
                at_control(self.save_category(me, viewer, &said).await, &[("changes", "mergeInto")], |()| {
                    let list = ws::Action::navigate(format!("/manage/categories/{}", said.item));
                    json!({"go": list, "message": "Saved", "tone": "success"})
                })
            }
            "categories.reset" => {
                self.reset_categories(me, said.item.to_owned()).await?;
                Ok(done("The categories are as the genres make them"))
            }
            "meta.match" => {
                let choice = checked(MatchChoice { source: said.text("source"), id: said.text("ref"), fields: None })?;
                self.match_title(me, said.text("target"), said.text("title"), choice).await?;
                Ok(done("Matched"))
            }
            "meta.unmatch" => {
                self.unmatch_title(me, said.text("target"), said.text("title")).await?;
                Ok(done("Left unmatched"))
            }
            "session.end" => {
                let session = match said.text("session") {
                    id if id.is_empty() || id == "current" => viewer.session,
                    id => number(&id)?,
                };
                self.core.sign_out(viewer, session).await.map_err(problem)?;
                if session == viewer.session {
                    Ok(json!({"go": ws::Action::navigate("/")}))
                } else {
                    Ok(done("Signed out"))
                }
            }
            "sessions.endOthers" => {
                self.core.sign_out_others(viewer).await.map_err(problem)?;
                Ok(done("Every other device is signed out"))
            }
            "search.forgetRecent" => {
                self.forget_recent_searches(me, ForgetRecentSearchesQuery::default()).await?;
                Ok(json!({"refresh": true}))
            }
            "interface.save" => {
                let values = said.params.get("values").cloned().unwrap_or_else(|| json!({}));
                let change: PreferencesChange = checked(typed(values, "/values")?)?;
                self.change_my_preferences(me, change).await?;
                Ok(done("Saved"))
            }
            channel_rows::FOR_ALL => {
                let default = typed(said.text("channel").into(), "/default")?;
                let now = self.set_default_module_channel(me, DefaultModuleChannel { default }).await?.into_value();
                Ok(done(&channel_rows::outcome(now.task.map(|t| t.title).as_deref(), None)))
            }
            channel_rows::FOR_ONE => {
                // Without a channel the module follows the one for all modules.
                let channel = match said.text("channel") {
                    none if none.is_empty() => None,
                    named => Some(typed(named.into(), "/channel")?),
                };
                let module = said.item.to_owned();
                let now = self.set_module_channel(me, module, ModuleChannelChoice { channel }).await?.into_value();
                let one = now.channels.modules.into_iter().find(|m| m.id == said.item);
                let why = one.and_then(|m| m.waiting).map(|w| w.words);
                Ok(done(&channel_rows::outcome(now.task.map(|t| t.title).as_deref(), why.as_deref())))
            }
            "task.cancel" => {
                self.core.cancel_task(viewer, number(said.item)?).await.map_err(problem)?;
                Ok(done("Stopping"))
            }
            "history.clear" => {
                self.clear_watch_history(me).await?;
                Ok(done("Your history is cleared"))
            }
            wms_library_screens::transcode::SAVE => self.transcode_manager_form(viewer, body.params.as_ref()).await,
            wms_library_screens::transcode::TEST => self.transcode_manager_look(viewer).await,
            wms_library_screens::transcode::SEND => {
                self.transcode_manager_send_item(viewer, body.item.as_deref()).await
            }
            // Commands the catalogue lists that this server doesn't run yet.
            _ if self.screens.command(op).is_some() => Err(Problem::planned(op)),
            _ => Err(super::screens::no_such_command()),
        }
    }

    /// Changes one category; what the form or the button left out stays.
    async fn save_category(&self, me: Caller, viewer: &Viewer, said: &Said<'_>) -> Result<(), Problem> {
        let key = said.text("category");
        let sent = |name: &str| said.params.contains_key(name).then(|| said.text(name));
        let into = sent("mergeInto");
        let folded = into.as_ref().is_some_and(|i| !i.is_empty());
        let mut order = None;
        // One that is folded into another has no place of its own.
        if let Some(place) = sent("place").and_then(|p| p.parse::<usize>().ok()).filter(|p| *p > 0 && !folded) {
            let list =
                self.library.categories(viewer, number(said.item)?, true).await.map_err(super::library_problem)?;
            let mut keys: Vec<String> = list.into_iter().map(|c| c.key).collect();
            if let Some(from) = keys.iter().position(|k| *k == key).filter(|from| from + 1 != place) {
                let moved = keys.remove(from);
                keys.insert((place - 1).min(keys.len()), moved);
                order = Some(keys);
            }
        }
        let change = CategoryChange {
            key,
            name: sent("name"),
            hidden: said.params.get("hidden").and_then(Value::as_bool),
            merge_into: into,
            picture_item: sent("pictureItem"),
        };
        let body = checked(CategoryArrangement { changes: Some(vec![change]), order })?;
        self.arrange_categories(me, said.item.to_owned(), body).await.map(|_| ())
    }

    /// Makes a list of the person's own, or with a rule a smart playlist.
    async fn make_list(&self, me: Caller, name: String, rule: Option<CollectionRule>) -> Result<(), Problem> {
        let kind = if rule.is_some() { CollectionKind::Smart } else { CollectionKind::Manual };
        let new = CollectionInput { name, description: None, kind: Some(kind), shared: None, rule };
        self.create_collection(me, checked(new)?).await.map(|_| ())
    }
}

/// Which of a music library's songs `queue.play` was asked for, when it was asked for some of them.
fn song_view(word: &str) -> Option<SongView> {
    Some(match word {
        "all" => SongView::All,
        "liked" => SongView::Liked,
        "played" => SongView::MostPlayed,
        "recent" => SongView::Recent,
        "newest" => SongView::Added,
        _ => return None,
    })
}

/// What `queue.play` is about: on a library's page the library; else a list named `collection-<number>`, or a title
/// (an album or an artist).
fn play_all(screen: &str, item: &str) -> Result<PlayAll, Problem> {
    Ok(match item.strip_prefix("collection-") {
        Some(list) => PlayAll::List(number(list)?),
        None if screen == "library" => PlayAll::Library(number(item)?),
        None => PlayAll::Title(number(item)?),
    })
}

/// Everything that was downloaded, and a scan afterwards.
impl App {
    /// Making room. The library checks that it is an administrator; what deletes files asks for the password again.
    async fn room_command(&self, me: Caller, op: &str, said: &Said<'_>) -> Result<Value, Problem> {
        let viewer = me.viewer()?.clone();
        crate::may_use(wms_api::Auth::Admin, Some(&viewer))?;
        let failed = super::library_problem;
        let given = || said.params.get("confirm").and_then(Given::read);
        match op {
            "room.pick" | "room.leave" => {
                self.library.room_pick(&viewer, number(said.item)?, op == "room.pick").await.map_err(failed)?;
                Ok(json!({"refresh": true}))
            }
            "room.none" => {
                self.library.room_pick_nothing(&viewer).await.map_err(failed)?;
                Ok(json!({"refresh": true}))
            }
            "room.back" => {
                self.library.put_back(&viewer, number(said.item)?).await.map_err(failed)?;
                Ok(done("It is back in its library"))
            }
            "room.delete" => {
                self.confirmed(&me, true, given).await?;
                self.library.delete_held(&viewer, number(said.item)?).await.map_err(failed)?;
                Ok(done("Deleted"))
            }
            _ => {
                self.confirmed(&me, true, given).await?;
                let moved = self.library.hold_picked(&viewer).await.map_err(failed)?;
                match moved.stayed.first() {
                    Some((title, why)) => {
                        let message = format!("{} couldn't be moved. {why}", isolate(title));
                        Ok(json!({"refresh": true, "message": message, "tone": "warning"}))
                    }
                    None => Ok(done("Moved to the holding folder")),
                }
            }
        }
    }

    /// A person's own calendar of episodes, and which shows an administrator wants to hear about.
    async fn coming_command(&self, me: Caller, op: &str, said: &Said<'_>) -> Result<Value, Problem> {
        let viewer = me.viewer()?.clone();
        match op {
            "calendar.make" => {
                let Some((host, port)) = me.road.reached.clone() else {
                    let words = "Open this page on the address your calendar can reach the server by.";
                    return Err(Problem::new(StatusCode::CONFLICT, "conflict", "That can't be done now").detail(words));
                };
                let scheme = if me.origin.secure { "https" } else { "http" };
                let host = if host.contains(':') { format!("[{host}]") } else { host };
                let base = match (scheme, port) {
                    ("https", 443) | ("http", 80) => format!("{scheme}://{host}"),
                    _ => format!("{scheme}://{host}:{port}"),
                };
                self.library.make_calendar(&viewer, base).await.map_err(super::library_problem)?;
                Ok(done("Your address is ready"))
            }
            "calendar.end" => {
                self.library.end_calendar(&viewer).await.map_err(super::library_problem)?;
                Ok(done("The address no longer works"))
            }
            "missing.skip" | "missing.collect" => {
                let season = number(&said.text("season"))?;
                let collect = op == "missing.collect";
                self.library
                    .collect_season(&viewer, number(said.item)?, season, collect)
                    .await
                    .map_err(super::library_problem)?;
                Ok(done("Saved"))
            }
            _ => {
                let quiet = op == "missing.hush";
                self.library.hush_missing(&viewer, number(said.item)?, quiet).await.map_err(super::library_problem)?;
                Ok(done("Saved"))
            }
        }
    }

    /// What people ask for, and what the administrator says to it. The library checks who may do which.
    async fn wish_command(&self, me: Caller, op: &str, said: &Said<'_>) -> Result<Value, Problem> {
        let viewer = me.viewer()?.clone();
        match op {
            "wish.allow" => {
                crate::may_use(wms_api::Auth::Admin, Some(&viewer))?;
                let on = said.params.get("on").and_then(Value::as_bool).unwrap_or(false);
                let values = Map::from_iter([("wishes".to_owned(), Value::Bool(on))]);
                self.change_settings(me, SettingsChange { values: Some(values), ..SettingsChange::default() }).await?;
                Ok(done("Saved"))
            }
            "wish.drop" => {
                self.library.drop_wish(&viewer, number(said.item)?).await.map_err(super::library_problem)?;
                Ok(done("Taken off the list"))
            }
            "wish.answer" => {
                let yes = match said.text("answer").as_str() {
                    "yes" => true,
                    "no" => false,
                    _ => return Err(Invalid::new("/params/answer", "Say yes or no.").into()),
                };
                let answered = self.library.answer_wish(&viewer, number(said.item)?, yes, &said.text("reply")).await;
                let wish = answered.map_err(super::library_problem)?;
                let title = isolate(&wish.title);
                let words = if yes { format!("Yes to {title}: it is coming") } else { format!("No to {title}") };
                self.tell_of_wish(&[wish.account], words, &wish.reply, "/page/wishes%2Fmine", None).await;
                Ok(
                    json!({"go": ws::Action::navigate("/page/wishes%2Fall"), "message": "They are told", "tone": "success"}),
                )
            }
            _ => {
                if !self.core.settings().await.map_err(problem)?.wishes {
                    return Err(Problem::not_found());
                }
                let year = match said.text("year") {
                    y if y.is_empty() => None,
                    y => Some(y.parse().unwrap_or(-1)),
                };
                let new = NewWish { kind: said.text("kind"), title: said.text("title"), year, note: said.text("note") };
                let title = isolate(&new.title);
                let asked = self.library.wish(&viewer, new).await.map_err(super::library_problem);
                if let Ok(Wished::Here(item)) = asked {
                    let go = ws::Action::navigate(format!("/item/{item}"));
                    return Ok(json!({"go": go, "message": "It is here already", "tone": "success"}));
                }
                if let Ok(Wished::Listed(id)) = asked {
                    let everyone = self.core.accounts_for_server().await.map_err(problem)?;
                    let admins: Vec<i64> = everyone
                        .iter()
                        .filter(|a| a.role == wms_core::Role::Admin && a.id != viewer.account.id)
                        .map(|a| a.id)
                        .collect();
                    let words = format!("{} would like {title}", isolate(viewer.account.shown_name()));
                    let link = format!("/page/wishes%2Fanswer%2F{id}");
                    // Several that wait are one, with the list behind it.
                    let several = wms_notify::Join::several("wishes", |n| {
                        let n = u64::try_from(n).unwrap_or_default();
                        (counted("{count} request is waiting", "{count} requests are waiting", n), String::new())
                    })
                    .to("/page/wishes%2Fall");
                    self.tell_of_wish(&admins, words, &said.text("note"), &link, Some(several)).await;
                }
                let controls = [("title", "title"), ("kind", "kind"), ("year", "year"), ("note", "note")];
                at_control(asked, &controls, |_| done("It is on the list"))
            }
        }
    }

    /// A title left for someone, and taking one off one's own Home. The library checks who may.
    /// Keeps what a person is woken with, as the form of the morning music page says it.
    async fn morning_command(&self, viewer: &Viewer, said: &Said<'_>) -> Result<Value, Problem> {
        use wms_library_screens::Players;
        let kept = self.library.morning(viewer).await.map_err(super::library_problem)?;
        let at = said.text("at");
        let at = at.split_once(':').and_then(|(h, m)| {
            let (h, m) = (h.parse::<i64>().ok()?, m.get(..2)?.parse::<i64>().ok()?);
            ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
        });
        let Some(at) = at else { return Ok(json!({"errors": {"at": "Choose a time."}})) };
        let device = said.text("device");
        // Only a device of this person's own, or the one that was picked before.
        let open = self.together.clone().map(super::SignedInPlayers).map(|p| p.players(viewer.account.id));
        let name = match open.unwrap_or_default().into_iter().find(|(id, _)| *id == device) {
            Some((_, name)) => name,
            None if device == kept.device => kept.device_name.clone(),
            None => return Ok(json!({"errors": {"device": "Choose a device."}})),
        };
        let whole =
            |key: &str, usual: i64| said.params.get(key).and_then(Value::as_f64).map_or(usual, |n| n.round() as i64);
        let new = wms_library::Morning {
            on: said.params.get("on").and_then(Value::as_bool).unwrap_or(false),
            at,
            days: wms_library::MorningDays::named(&said.text("days")).unwrap_or(kept.days),
            device,
            device_name: name,
            play: said.text("play"),
            loud: whole("loud", kept.loud),
            grows: whole("grows", kept.grows),
        };
        let on = new.on;
        let saved = self.library.keep_morning(viewer, new, jiff::ZonedDateTime::now().datetime()).await;
        at_control(
            saved.map_err(super::library_problem),
            &[("at", "at"), ("device", "device"), ("play", "play"), ("loud", "loud")],
            |()| {
                let message = if on { "Your music will wake you" } else { "Saved. It is off" };
                json!({"refresh": true, "message": message, "tone": "success"})
            },
        )
    }

    async fn note_command(&self, viewer: &Viewer, op: &str, said: &Said<'_>) -> Result<Value, Problem> {
        if op == "note.dismiss" {
            self.library.dismiss_note(viewer, number(said.item)?).await.map_err(super::library_problem)?;
            return Ok(json!({"refresh": true}));
        }
        let item = number(said.item)?;
        let Ok(to) = said.text("to").parse::<i64>() else {
            return Ok(json!({"errors": {"to": "Choose someone."}}));
        };
        let title = self.library.item(viewer, item).await.map_err(super::library_problem)?;
        let sent = self.library.send_note(viewer, to, item, &said.text("line")).await.map_err(super::library_problem);
        let page = if title.kind == wms_library::ItemKind::Show { "show" } else { "item" };
        if sent.is_ok()
            && let Some(notify) = &self.notify
        {
            let (from, of) = (isolate(viewer.account.shown_name()), isolate(&title.title));
            let mut note = wms_notify::Note::new(wms_notify::Kind::People, format!("{from} sent you {of}"));
            let line = said.text("line");
            note.body = if line.trim().is_empty() { String::new() } else { isolate(line.trim()) };
            note.item = item;
            note.link = format!("/{page}/{item}");
            // Sent again, the new line takes the old one's place.
            let join = wms_notify::Join::again(format!("sent:{}:{item}", viewer.account.id));
            if let Err(error) = notify.notes().send_joined(&[to], note, "", Some(join)).await {
                tracing::warn!(%error, "someone wasn't told of a title sent to them");
            }
        }
        at_control(
            sent,
            &[("line", "line")],
            |()| json!({"go": ws::Action::navigate(format!("/{page}/{item}")), "message": "Sent", "tone": "success"}),
        )
    }

    async fn tell_of_wish(&self, to: &[i64], title: String, body: &str, link: &str, join: Option<wms_notify::Join>) {
        let Some(notify) = &self.notify else { return };
        let mut note = wms_notify::Note::new(wms_notify::Kind::Requests, title);
        note.body = if body.is_empty() { String::new() } else { isolate(body) };
        note.link = link.to_owned();
        if let Err(error) = notify.notes().send_joined(to, note, "", join).await {
            tracing::warn!(%error, "nobody was told of a wish");
        }
    }

    /// Watching with others: finding something for everyone chosen, and marking what they watched together.
    async fn sofa_command(&self, viewer: &Viewer, op: &str, said: &Said<'_>) -> Result<Value, Problem> {
        use wms_library_screens::{Looking, sofa_titles};
        if !viewer.account.role.is_adult() {
            return Err(Problem::not_found());
        }
        let named = said.params.iter().filter(|(_, on)| on.as_bool() == Some(true));
        let mut people: Vec<i64> =
            named.filter_map(|(key, _)| key.strip_prefix("person-")?.parse().ok()).take(20).collect();
        people.extend(said.text("people").split('-').filter_map(|p| p.parse::<i64>().ok()).take(20));
        let draw = said.text("draw").parse().ok().filter(|d| *d > 0);
        let looking = Looking {
            people,
            minutes: said.text("minutes").parse().unwrap_or(0),
            kind: said.text("kind"),
            draw: draw.unwrap_or_else(|| jiff::Timestamp::now().as_millisecond() % 1_000_000 + 1),
            skip: said.text("skip").split('-').filter_map(|p| p.parse().ok()).take(30).collect(),
            home: said.text("home") == "1",
        };
        match op {
            "sofa.play" => {
                let title = self.library.item(viewer, number(&said.title()?)?).await.map_err(super::library_problem)?;
                Ok(json!({"go": ws::Action::play(title.id.to_string())}))
            }
            "sofa.chance" => {
                let found = sofa_titles(&self.core, &self.library, viewer, &looking, 12);
                let found = found.await.map_err(super::library_problem)?;
                if found.is_empty() {
                    return Ok(json!({"message": "Nothing fits all of that.", "tone": "warning"}));
                }
                let at = jiff::Timestamp::now().as_microsecond().unsigned_abs() % found.len() as u64;
                let title = found[usize::try_from(at).unwrap_or(0)];
                Ok(json!({"go": ws::Action::navigate(format!("/item/{title}"))}))
            }
            _ => {
                let item = number(&said.title()?)?;
                let seen = wms_library::ProgressInput { position_ms: 0, watched: Some(true), made_at: None };
                let title = self.library.item(viewer, item).await.map_err(super::library_problem)?;
                self.library.save_progress(viewer, item, seen).await.map_err(super::library_problem)?;
                self.core.tell(wms_core::Change::Progress { account: viewer.account.id });
                let mut marked = Vec::new();
                for person in self.core.watches_with(viewer).await.map_err(problem)? {
                    let id = person.account.id;
                    // Someone who may not see it is passed over, and nothing is said of it.
                    if !looking.people.contains(&id) || self.library.save_progress(&person, item, seen).await.is_err() {
                        continue;
                    }
                    self.core.tell(wms_core::Change::Progress { account: id });
                    marked.push(id);
                }
                if let Some(notify) = &self.notify {
                    let mut note = wms_notify::Note::new(
                        wms_notify::Kind::People,
                        format!("{} is marked as watched", isolate(&title.title)),
                    );
                    note.body = format!("{} says you watched it together.", isolate(viewer.account.shown_name()));
                    note.item = item;
                    note.link = format!("/item/{item}");
                    if let Err(error) = notify.notes().send(&marked, note, "").await {
                        tracing::warn!(%error, "nobody was told of a title marked as watched together");
                    }
                }
                let go = ws::Action::navigate(format!("/item/{item}"));
                Ok(json!({"go": go, "message": "Marked as watched for all of you", "tone": "success"}))
            }
        }
    }
}

fn forget_all() -> ForgetRequest {
    ForgetRequest { files: Some(true), details: Some(true), rescan: Some(true) }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_rule_is_read_from_the_controls_named_for_it() {
        let params = json!({"name": "Mine", "rule.libraryTypes": ["movies"], "rule.genres.0": ["Drama"],
            "rule.genres.1": [], "rule.genres.2": ["Western"], "rule.yearFrom": 1990, "rule.search": ""});
        let got = rule(Some(&sent_rule(params.as_object().unwrap()))).ok().unwrap();
        assert_eq!(got.library_types, Some(vec!["movies".to_owned()]));
        assert_eq!(got.genres, Some(vec!["Drama".to_owned(), "Western".to_owned()]));
        assert_eq!((got.year_from, got.search), (Some(1990), None));
    }

    /// A name that is wrong here would leave a command open to everyone.
    #[test]
    fn every_command_has_the_rule_of_its_operation() {
        for (command, id) in SAME_AS {
            assert!(operation_of(command).is_some(), "{command}: the API has no {id}");
        }
        assert_eq!(operation_of("comment.add").unwrap().auth, wms_api::Auth::Adult);
        for command in [
            "canvas.make",
            "canvas.remove",
            "podcast.follow",
            "episode.drop",
            "library.create",
            channel_rows::FOR_ALL,
            channel_rows::FOR_ONE,
        ] {
            assert_eq!(operation_of(command).unwrap().auth, wms_api::Auth::Admin, "{command}");
        }
    }

    #[test]
    fn play_all_knows_a_library_from_a_title_and_a_list() {
        assert_eq!(play_all("library", "3").unwrap(), PlayAll::Library(3));
        assert_eq!(play_all("detail", "3").unwrap(), PlayAll::Title(3));
        assert_eq!(play_all("detail", "collection-3").unwrap(), PlayAll::List(3));
        assert!(play_all("library", "").is_err());
    }

    #[test]
    fn a_forms_rule_leaves_out_what_is_empty_and_reads_numbers() {
        let sent = json!({"libraryTypes": ["movies"], "genres": [], "search": " ", "yearFrom": "2020", "ratingMin": "7.5", "watched": ""});
        let r = rule(Some(&sent)).unwrap();
        assert_eq!((r.library_types, r.genres, r.search), (Some(vec!["movies".to_owned()]), None, None));
        assert_eq!((r.year_from, r.rating_min, r.watched), (Some(2020), Some(7.5), None));
        let wrong = rule(Some(&json!({"yearFrom": "soon"}))).map(|_| ());
        let said = at_control(wrong, &[("rule/", "rule.*")], |()| Value::Null).unwrap();
        assert_eq!(said, json!({"errors": {"rule.yearFrom": "Give a number."}}));
    }
}
