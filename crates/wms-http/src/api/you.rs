// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The commands of the pages about people: `you.*`, about the person asking and nobody else, and `profiles.*`, about a
//! profile they look after.
//!
//! As with the administrator's screens, nothing is decided here: each command turns the form into the body the JSON
//! route takes, checks it the way the router would, and calls the same handler. The router's own check of who may call
//! a route is made here again (an adult's routes take an adult), and a profile has to be one the person looks after
//! and not their own, before any handler is asked.

use http::StatusCode;
use serde_json::{Map, Value, json};
use witty_client_api::Validate;
use witty_client_api::types::*;
use witty_screens::{Action, Answer, Node};
use wms_api::Problem;
use wms_api::server::{AccountsApi, HistoryApi, ItemsApi, MeApi, NotificationsApi, P2pApi, SettingsApi};
use wms_words::{counted, isolate};

use super::admin::{Form, answer_or_problem, body, done, id_of, noted, put, said};
use crate::{App, Caller};

/// The page of the profiles list, to go back to once a profile is gone.
const PROFILES: &str = "/page/profiles%2Fall";

/// A section of the page, sent in place of the one with the same id: what is shown once and never kept in a page.
fn node(id: &str, component: &str, props: Value, children: Vec<Node>) -> Result<Node, Problem> {
    let mut n: Node = serde_json::from_value(json!({"type": component, "id": id, "props": props}))
        .map_err(|e| Problem::internal(&e))?;
    n.children = children;
    Ok(n)
}

/// A copy to the clipboard.
fn copy(words: String) -> Action {
    Action { kind: "copy".into(), ..Action::default() }.with("text", words)
}

/// The refusal for what only an adult's profile may do.
fn adults_only() -> Problem {
    Problem::forbidden().detail("Only an adult's profile can do this.")
}

/// The parent who is at a child's device, from the form: by the PIN, or else by name and password. The rest of what
/// is asked goes with it.
fn from_a_parent(form: &Form<'_>, asked: Value) -> Value {
    let mut asked = if let Value::Object(asked) = asked { asked } else { Map::new() };
    match form.typed("parentsPin") {
        Some(pin) => _ = asked.insert("parentsPin".into(), pin.into()),
        None => {
            for name in ["name", "password", "code"] {
                put(&mut asked, name, form.typed(name));
            }
        }
    }
    asked.into()
}

/// The ages and the times a parent chose for a profile on its own device. What says nothing stays as it is.
fn own_limits(form: &Form<'_>) -> Value {
    let age = |chosen: String| if chosen == "none" { Some(-1) } else { chosen.parse::<i32>().ok() };
    let mut limits = Limits::default();
    time(&mut limits, form);
    let mut asked = Map::from_iter([("time".to_owned(), json!(limits.time.unwrap_or_default()))]);
    put(&mut asked, "maxAge", form.typed("age").and_then(age));
    let mut kinds = Map::new();
    for kind in ["film", "tv", "game", "music", "book"] {
        put(&mut kinds, kind, form.typed(&format!("kind-{kind}")).and_then(age));
    }
    asked.insert("kinds".into(), kinds.into());
    asked.into()
}

/// A typed password, twice: the two have to match.
fn twice(form: &Form<'_>) -> Result<String, Problem> {
    let new = form.text("new").unwrap_or_default();
    if form.text("again").unwrap_or_default() != new {
        return Err(Problem::new(
            StatusCode::BAD_REQUEST,
            "invalid",
            "That didn't work. Reload the page and try again.",
        )
        .wrong("/again", "These two don't match yet."));
    }
    Ok(new)
}

/// The picture a form chose: none for the first letter.
fn picture(form: &Form<'_>) -> Value {
    match form.typed("shape") {
        Some(shape) => json!({"shape": shape, "colour": form.typed("colour").unwrap_or_else(|| "blue".into())}),
        None => Value::Null,
    }
}

/// A list typed with commas between, or nothing for an empty one.
fn listed(form: &Form<'_>, key: &str) -> Option<Vec<String>> {
    let words: Vec<String> =
        form.text(key)?.split(',').map(str::trim).filter(|w| !w.is_empty()).map(str::to_owned).collect();
    (!words.is_empty()).then_some(words)
}

/// The account a command names: in its params, or the form's item.
fn account_of(form: &Form<'_>, request: &CommandRequest) -> Result<String, Problem> {
    id_of(form, request, "account")
}

impl App {
    /// Runs one of the people pages' commands, answering WittyScreens' Answer.
    pub(crate) async fn people_command(
        &self,
        caller: &Caller,
        op: &str,
        request: &CommandRequest,
        upload: Option<&crate::uploads::Taken>,
    ) -> Result<Value, Problem> {
        caller.viewer()?;
        let result = if op.starts_with("profiles.") {
            self.profiles_command(caller, op, request).await
        } else if op.starts_with("you.look.") {
            let empty = Map::new();
            let form = Form(request.params.as_ref().unwrap_or(&empty));
            self.look_command(caller.clone(), op, request, &form, upload).await
        } else {
            self.you_command(caller, op, request).await
        };
        let answer = match result {
            Ok(answer) => answer,
            Err(p) => answer_or_problem(op, p)?,
        };
        serde_json::to_value(answer).map_err(|e| Problem::internal(&e))
    }

    /// What the person does for themself. No command here takes another account.
    async fn you_command(&self, caller: &Caller, op: &str, request: &CommandRequest) -> Result<Answer, Problem> {
        let empty = Map::new();
        let form = Form(request.params.as_ref().unwrap_or(&empty));
        let viewer = caller.viewer()?;
        let adult = viewer.account.role.is_adult();
        let c = caller.clone();
        // The routes behind these take an adult.
        let for_adults = matches!(
            op,
            "you.confirm"
                | "you.password"
                | "you.twoFactor.start"
                | "you.twoFactor.on"
                | "you.twoFactor.off"
                | "you.away.invite"
                | "you.pair.check"
                | "you.pair.answer"
        );
        if for_adults && !adult {
            return Err(adults_only());
        }
        match op {
            "you.confirm" => {
                let password = form.text("password").unwrap_or_default();
                let confirmation: Confirmation = body(json!({"password": password, "code": form.typed("code")}))?;
                self.confirm_me(c, confirmation)
                    .await
                    .map_err(|p| if p.code() == "wrong_password" { p.field("/password") } else { p })?;
                Ok(done("Thank you. You can go ahead."))
            }
            "you.names" => {
                let picture = picture(&form);
                if adult || viewer.limits.can(wms_core::Feature::EditProfile) {
                    // Kids and guests keep the username they were given.
                    let name = if adult { form.text("name").unwrap_or_default() } else { viewer.account.name.clone() };
                    let input: AccountInput = body(json!({
                        "name": name,
                        "displayName": form.typed("displayName"),
                        "picture": picture,
                    }))?;
                    self.update_account(c, viewer.account.id.to_string(), input).await?;
                } else {
                    // Their limits keep their names as they are; anyone chooses their own picture.
                    let choice: PictureChoice = body(json!({"picture": picture}))?;
                    self.set_my_picture(c, choice).await?;
                }
                Ok(done("Saved."))
            }
            "you.parent.time" => {
                let asked = json!({"minutes": form.int("minutes").unwrap_or(0)});
                let asked: ExtraTimeRequest = body(from_a_parent(&form, asked))?;
                let minutes = asked.minutes;
                self.ask_for_extra_time(c, asked).await?;
                Ok(done(&counted(
                    "{count} more minute today.",
                    "{count} more minutes today.",
                    minutes.unsigned_abs().into(),
                )))
            }
            "you.watched.nfo" => {
                self.read_watched_from_nfo(c).await?;
                Ok(done("Looking through the files. You get a notification when it's done."))
            }
            "you.time.ask" => {
                let asked: ExtraTime = body(json!({"minutes": form.int("minutes").unwrap_or(0)}))?;
                self.request_extra_time(c, asked).await?;
                Ok(done("Asked. You'll see the answer here."))
            }
            "you.title.ask" => {
                let asked: TitleAsk = body(json!({"words": form.typed("words").unwrap_or_default()}))?;
                self.request_title(c, asked).await?;
                Ok(done("Asked. You'll see the answer here."))
            }
            "you.parent.limits" => {
                let asked: MyLimitsChange = body(from_a_parent(&form, own_limits(&form)))?;
                self.change_my_limits(c, asked).await?;
                Ok(done("Limits saved."))
            }
            "you.corner" => {
                let on = form.flag("value").or_else(|| form.flag("showUsername")).unwrap_or(false);
                let choice: CornerChoice = body(json!({"showUsername": on}))?;
                self.set_my_corner(c, choice).await?;
                Ok(Answer::message("Saved.", "success"))
            }
            "you.playing" => {
                // Each tab is a form of its own: what it doesn't hold stays as it is.
                let flags = |names: &[&str]| -> Map<String, Value> {
                    names.iter().filter_map(|n| Some(((*n).to_owned(), form.flag(n)?.into()))).collect()
                };
                let typed = |names: &[&str]| -> Map<String, Value> {
                    names.iter().filter_map(|n| Some(((*n).to_owned(), form.typed(n)?.into()))).collect()
                };
                let mut change =
                    flags(&["canvases", "posterTilt", "keyLegend", "legalNotes", "together", "activityButton"]);
                change.extend(typed(&["gameTitles", "spoilers"]));
                if let Some(n) = form.int("stillWatching") {
                    change.insert("stillWatching".into(), n.into());
                }
                let skips = ["intros", "recaps", "credits", "adverts", "previews", "others", "asFileSays"];
                change.insert("autoSkip".into(), flags(&skips).into());
                let content = content_filters(&form);
                if !content.is_empty() {
                    change.insert("contentFilters".into(), content.into());
                }
                let change: PreferencesChange = body(change.into())?;
                self.change_my_preferences(c, change).await?;
                Ok(done("Saved."))
            }
            "you.password" => {
                let new = twice(&form)?;
                let change: PasswordChange =
                    body(json!({"current": form.text("current").unwrap_or_default(), "new": new}))?;
                self.change_my_password(c, change)
                    .await
                    .map_err(|p| if p.code() == "wrong_password" { p.field("/current") } else { p })?;
                Ok(done("Password changed. Your other devices are signed out."))
            }
            "you.twoFactor.start" => {
                let setup = self.start_two_factor(c).await?.into_value();
                // The secret is shown once, here, and never kept in a page.
                let key: Vec<String> =
                    setup.secret.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect();
                let shown = node(
                    "tf-setup",
                    "Stack",
                    json!({"direction": "column", "gap": "s"}),
                    vec![
                        node(
                            "tf-qr",
                            "QR",
                            json!({"value": setup.uri, "label": "Scan with your authenticator app"}),
                            vec![],
                        )?,
                        node(
                            "tf-key",
                            "Text",
                            json!({"text": format!("Or type the key: {}", isolate(&key.join(" "))), "role": "body", "format": "plain"}),
                            vec![],
                        )?,
                    ],
                )?;
                Ok(Answer::default()
                    .with_replace([shown])
                    .with_message("Add it to your app, then type the code it shows.", "info"))
            }
            "you.twoFactor.on" => {
                let code: TwoFactorCode = body(json!({"code": form.text("code").unwrap_or_default()}))?;
                let codes = self.turn_on_two_factor(c, code).await?.into_value().codes;
                let lines: Vec<String> = codes.iter().map(|c| isolate(&format!("- {c}"))).collect();
                let words = format!(
                    "**Save these recovery codes now.** Each works once, in place of a code, if you lose your phone. They won't be shown again.\n\n{}",
                    lines.join("\n")
                );
                let shown =
                    node("tf-setup", "Text", json!({"text": words, "role": "body", "format": "markdown"}), vec![])?;
                let gone = node("tf-turn-on", "Text", json!({"text": "On for your account.", "role": "body"}), vec![])?;
                Ok(Answer::go(copy(codes.join("\n")))
                    .with_replace([shown, gone])
                    .with_message("Two-step sign-in is on. The recovery codes were copied too.", "success"))
            }
            "you.twoFactor.off" => {
                self.turn_off_two_factor(c).await?;
                Ok(done("Two-step sign-in is off."))
            }
            "you.away.invite" => {
                let invite: P2pInviteRequest = body(json!({
                    "userId": form.typed("user"),
                    "password": form.typed("password"),
                    "twoFactorCode": form.typed("code"),
                }))?;
                let made = self.create_p2p_invite(c, invite).await?.into_value();
                let minutes = made.expires_in_sec / 60;
                let label = format!("Signs in as {}. Works once, for {minutes} minutes.", isolate(&made.user.name));
                // The invitation is a way in: it is shown once, and never kept in a page.
                let shown = node("invite-out", "QR", json!({"value": made.link, "label": label, "size": "l"}), vec![])?;
                let words = format!(
                    "Scan the code with the other device, or open the link that was copied. The server's id ends in {}.",
                    isolate(&made.id_ending)
                );
                Ok(Answer::go(copy(made.link)).with_replace([shown]).with_message(words, "success"))
            }
            "you.away.remove" => {
                self.remove_p2p_device(c, id_of(&form, request, "id")?, RemoveP2pDeviceQuery::default()).await?;
                Ok(done("The device was removed."))
            }
            "you.pair.check" => {
                let code: PairingCode = body(json!({"code": form.text("code").unwrap_or_default()}))?;
                let asking = self.find_pairing(c, code).await?.into_value();
                let mut device = asking.device;
                if !asking.platform.is_empty() {
                    device = format!("{device} ({})", asking.platform);
                }
                Ok(said(&format!(
                    "{} at {} wants to sign in to this server. Only continue if you are looking at that code on your own TV right now.",
                    isolate(&device),
                    isolate(&asking.address)
                )))
            }
            "you.pair.answer" => {
                let code = form.text("code").unwrap_or_default();
                let found: PairingCode = body(json!({"code": code}))?;
                let asking = self.find_pairing(c.clone(), found).await?.into_value();
                let approve = form.typed("answer").is_none_or(|a| a != "refuse");
                let answer: PairingAnswer =
                    body(json!({"code": code, "approve": approve, "accountId": form.typed("account")}))?;
                self.answer_pairing(c, asking.id, answer).await?;
                Ok(if approve {
                    noted(
                        format!(
                            "{} is now signed in. It will continue by itself in a moment.",
                            isolate(&asking.device)
                        ),
                        "success",
                    )
                } else {
                    noted("The sign-in was refused. The TV has been told.", "info")
                })
            }
            "you.notifications.open" => {
                let id = id_of(&form, request, "id")?;
                let read: NotificationsRead = body(json!({"ids": [id]}))?;
                self.read_notifications(c.clone(), read).await?;
                let list =
                    self.list_notifications(c, ListNotificationsQuery { limit: Some(200), ..Default::default() });
                let link = list.await?.into_value().notifications.into_iter().find(|n| n.id == id).and_then(|n| n.link);
                Ok(match link.filter(|l| l.starts_with('/')) {
                    Some(to) => Answer::go(Action::navigate(to)),
                    None => Answer::refresh(),
                })
            }
            "you.notifications.read" => {
                let read: NotificationsRead = body(json!({}))?;
                self.read_notifications(c, read).await?;
                Ok(done("Marked as read."))
            }
            "you.notifications.clear" => {
                self.clear_notifications(c).await?;
                Ok(done("Cleared."))
            }
            "you.notifications.remove" => {
                self.remove_notification(c, id_of(&form, request, "id")?).await?;
                Ok(done("Cleared."))
            }
            "you.notifications.choices" => {
                let kinds = wms_notify::Kind::ALL.map(wms_notify::Kind::as_str);
                let choices: Vec<Value> =
                    kinds.iter().filter_map(|k| form.flag(k).map(|on| json!({"kind": k, "on": on}))).collect();
                let set: NotificationChoices = body(json!({"choices": choices}))?;
                self.set_notification_choices(c, set).await?;
                Ok(done("Saved."))
            }
            _ => Err(Problem::not_found().detail("There's no such command.")),
        }
    }

    /// A profile this person looks after, never their own. Anyone else's is "not found".
    async fn looked_after(&self, caller: &Caller, id: &str) -> Result<Account, Problem> {
        let me = caller.viewer()?.account.id.to_string();
        let accounts = self.list_accounts(caller.clone()).await?.into_value().accounts;
        accounts
            .into_iter()
            .find(|a| a.id == id && a.id != me)
            .ok_or_else(|| Problem::not_found().detail("There's no such profile, or it isn't one you look after."))
    }

    /// What someone does for the profiles they look after.
    async fn profiles_command(&self, caller: &Caller, op: &str, request: &CommandRequest) -> Result<Answer, Problem> {
        let empty = Map::new();
        let form = Form(request.params.as_ref().unwrap_or(&empty));
        let viewer = caller.viewer()?;
        // Every route behind these takes an adult; the household's settings an administrator.
        if !viewer.account.role.is_adult() {
            return Err(adults_only());
        }
        let c = caller.clone();
        match op {
            "profiles.add" => {
                let role = form.typed("role").unwrap_or_else(|| "kids".into());
                let new: NewAccount = body(json!({
                    "name": form.text("name").unwrap_or_default(),
                    "password": form.typed("password"),
                    "role": role,
                }))?;
                let made = self.create_account(c.clone(), new).await?.into_value();
                if let Some(display) = form.typed("displayName") {
                    let input: AccountInput = body(json!({"name": made.name, "displayName": display}))?;
                    self.update_account(c.clone(), made.id.clone(), input).await?;
                }
                if role == "kids"
                    && let Some(age) = form.typed("age")
                {
                    let mut limits = self.get_limits(c.clone(), made.id.clone()).await?.into_value();
                    limits.ages = age.parse().ok().map(|age| AgeLimit { age, unrated: false });
                    limits.validate("")?;
                    self.set_limits(c.clone(), made.id.clone(), limits).await?;
                }
                // Until this is saved, and if it can't be, everything modules add stays off.
                let switches = module_switches(&form);
                if role == "kids" && !switches.is_empty() {
                    self.set_module_switches(c, made.id.clone(), ModuleSwitchesChange { switches }).await?;
                }
                Ok(Answer::go(Action::navigate(format!("/page/profiles%2F{}", made.id)))
                    .with_message(format!("Profile \"{}\" added.", isolate(&made.name)), "success"))
            }
            "profiles.house" => {
                if !viewer.is_admin() {
                    return Err(Problem::forbidden().detail("Only the administrator can change this."));
                }
                let mut m = Map::new();
                put(&mut m, "parentsPin", form.typed("parentsPin"));
                put(&mut m, "ratingCountry", form.typed("ratingCountry"));
                put(&mut m, "adultsManageKids", form.typed("adultsManageKids").map(|w| w == "adults"));
                let change: SettingsChange = body(Value::Object(m))?;
                self.change_settings(c, change).await?;
                Ok(done("Saved."))
            }
            "profiles.clearPin" => {
                if !viewer.is_admin() {
                    return Err(Problem::forbidden().detail("Only the administrator can change this."));
                }
                let change: SettingsChange = body(json!({"parentsPin": ""}))?;
                self.change_settings(c, change).await?;
                Ok(done("The parents' PIN is removed."))
            }
            _ => {
                let id = account_of(&form, request)?;
                let target = self.looked_after(caller, &id).await?;
                self.profile_command(c, op, &form, &target).await
            }
        }
    }

    /// What someone does for one profile they look after.
    async fn profile_command(&self, c: Caller, op: &str, form: &Form<'_>, a: &Account) -> Result<Answer, Problem> {
        let name = isolate(a.display_name.as_deref().filter(|n| !n.is_empty()).unwrap_or(&a.name));
        let id = a.id.clone();
        match op {
            "profiles.names" => {
                let input: AccountInput = body(json!({
                    "name": form.text("name").unwrap_or_default(),
                    "displayName": form.typed("displayName"),
                    "picture": picture(form),
                }))?;
                self.update_account(c, id, input).await?;
                Ok(done("Saved."))
            }
            "profiles.password" => {
                let reset: PasswordReset = body(json!({"password": twice(form)?}))?;
                self.reset_password(c, id, reset).await?;
                Ok(done(&format!("New password saved for {name}. They're signed out on their devices.")))
            }
            "profiles.removePassword" => {
                self.remove_password(c, id).await?;
                Ok(done(&format!("{name} now signs in with a tap on your home network.")))
            }
            "profiles.extra" => {
                let extra: ExtraTime = body(json!({"minutes": form.int("minutes").unwrap_or(0)}))?;
                let minutes = extra.minutes;
                self.give_extra_time(c, id, extra).await?;
                Ok(done(&counted(
                    &format!("{name} has {{count}} more minute today."),
                    &format!("{name} has {{count}} more minutes today."),
                    minutes.unsigned_abs().into(),
                )))
            }
            "profiles.noTime" => {
                self.refuse_extra_time(c, id).await?;
                Ok(done(&format!("{name} is told that the answer is no for now.")))
            }
            "profiles.answerTitle" => {
                let answer = form.text("answer").unwrap_or_default();
                let chosen: TitleRequestAnswer = body(json!({"answer": answer, "itemId": form.typed("title")}))?;
                self.answer_title_request(c, id.clone(), form.text("request").unwrap_or_default(), chosen).await?;
                let words = match answer.as_str() {
                    "once" => format!("{name} can open it, for this once."),
                    "today" => format!("{name} can open it today."),
                    _ => format!("{name} is told that the answer is no for now."),
                };
                let back = super::title_requests::page_of(a.id.parse().unwrap_or_default());
                Ok(Answer::go(Action::navigate(back)).with_message(words, "success"))
            }
            "profiles.askedFind" => {
                let typed = form.0.keys().find_map(|k| Some((k.strip_prefix("asked-")?, form.typed(k)?)));
                let (request, words) = typed.ok_or_else(|| {
                    Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right")
                        .detail("Type part of its name.")
                })?;
                Ok(Answer::go(Action::navigate(wms_admin_screens::asked_found_at(&id, request, &words))))
            }
            "profiles.remove" => {
                self.delete_account(c, id).await?;
                Ok(Answer::go(Action::navigate(PROFILES))
                    .with_message(format!("Profile \"{name}\" removed."), "success"))
            }
            "profiles.find" => {
                let words = form.typed("words").ok_or_else(|| {
                    Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
                        .wrong("/words", "Type part of its name.")
                })?;
                Ok(Answer::go(Action::navigate(wms_admin_screens::found_at(&id, &words))))
            }
            "profiles.forget" => {
                self.clear_activity(c, id).await?;
                Ok(done("Forgotten."))
            }
            "profiles.content" => {
                let change: ContentFiltersChange = body(content_filters(form).into())?;
                self.set_content_filters(c, id, change).await?;
                Ok(done("Saved."))
            }
            "profiles.genre" | "profiles.title" => {
                let mut l = self.get_limits(c.clone(), id.clone()).await?.into_value();
                let rule = form.text("rule").unwrap_or_default();
                if op == "profiles.genre" {
                    choose_genre(&mut l, &form.text("genre").unwrap_or_default(), &rule);
                } else {
                    let title = form.text("id").unwrap_or_default();
                    let mut kind = form.text("kind").unwrap_or_default();
                    if kind == "refused" {
                        // The report names a title and not its kind.
                        let found = self.get_item(c.clone(), title.clone()).await?.into_value();
                        kind = if found.kind == ItemKind::Show { "show" } else { "item" }.into();
                    }
                    choose_title(&mut l, &kind, &title, &rule);
                }
                l.validate("")?;
                self.set_limits(c, id, l).await?;
                Ok(done("Limits saved."))
            }
            "profiles.see" | "profiles.do" | "profiles.time" => {
                let mut l = self.get_limits(c.clone(), id.clone()).await?.into_value();
                match op {
                    "profiles.see" => see(&mut l, form),
                    "profiles.do" => can_do(&mut l, form)?,
                    _ => time(&mut l, form),
                }
                l.validate("")?;
                // First, so that a refusal leaves the rest as it was. A switch that isn't in the form stays as it is.
                let switches = module_switches(&form);
                if op == "profiles.do" && !switches.is_empty() {
                    self.set_module_switches(c.clone(), id.clone(), ModuleSwitchesChange { switches }).await?;
                }
                self.set_limits(c, id, l).await?;
                Ok(done("Limits saved."))
            }
            "profiles.anew" => {
                self.start_limits_anew(c, id).await?;
                Ok(done("New limits are set. They are strict: look through them now."))
            }
            _ => Err(Problem::not_found().detail("There's no such command.")),
        }
    }
}

/// The content filters a form was sent with: only the kinds it holds.
fn content_filters(form: &Form<'_>) -> Map<String, Value> {
    let mut all = Map::new();
    for kind in ["violence", "language", "nudity", "sex", "drugs", "frightening", "flashing", "discrimination", "other"]
    {
        let mut one = Map::new();
        if let Some(act) = form.typed(kind) {
            one.insert("action".into(), act.into());
        }
        if let Some(from) = form.int(&format!("from-{kind}")) {
            one.insert("from".into(), from.into());
        }
        if !one.is_empty() {
            all.insert(kind.into(), one.into());
        }
    }
    all
}

/// Hides a genre, shows only the ones chosen so, or lets it go.
fn choose_genre(l: &mut Limits, genre: &str, rule: &str) {
    for (list, rules) in [(&mut l.blocked_genres, "hide"), (&mut l.only_genres, "only")] {
        let mut named = list.take().unwrap_or_default();
        named.retain(|g| g.to_lowercase() != genre.to_lowercase());
        if rule == rules {
            named.push(genre.to_owned());
        }
        *list = (!named.is_empty()).then_some(named);
    }
}

/// Names a title, a show or a collection as always or never allowed, or lets it go by its rating.
fn choose_title(l: &mut Limits, kind: &str, id: &str, rule: &str) {
    for (titles, rules) in [(&mut l.blocked, "never"), (&mut l.allowed, "always")] {
        let mut all = titles.take().unwrap_or_default();
        let list = match kind {
            "collection" => &mut all.collection_ids,
            "show" => &mut all.show_ids,
            _ => &mut all.item_ids,
        };
        let mut ids = list.take().unwrap_or_default();
        ids.retain(|i| i != id);
        if rule == rules {
            ids.push(id.to_owned());
        }
        *list = (!ids.is_empty()).then_some(ids);
        let any = all.item_ids.is_some() || all.show_ids.is_some() || all.collection_ids.is_some();
        *titles = any.then_some(all);
    }
}

/// An age chosen in a select: a number, or "none".
fn age_of(value: Option<String>) -> Option<i32> {
    value.and_then(|v| v.parse().ok())
}

/// What a profile sees, from the form: ages, ages by kind, libraries, genres and tags. Titles and collections named
/// one by one are kept as they are.
fn see(l: &mut Limits, form: &Form<'_>) {
    if let Some(age) = form.typed("age") {
        let unrated = form.flag("unrated").unwrap_or(false);
        l.ages = age_of(Some(age)).map(|age| AgeLimit { age, unrated });
    }
    let mut kinds = l.kinds.clone().unwrap_or_default();
    for (k, slot) in [
        ("film", &mut kinds.film),
        ("tv", &mut kinds.tv),
        ("game", &mut kinds.game),
        ("music", &mut kinds.music),
        ("book", &mut kinds.book),
    ] {
        let Some(choice) = form.typed(&format!("kind-{k}")) else { continue };
        let unrated = form.flag(&format!("unrated-{k}")).unwrap_or(false);
        *slot = match choice.as_str() {
            "same" => None,
            // No age limit for this kind: the highest age there is, and anything unrated.
            "none" => Some(AgeLimit { age: 21, unrated: true }),
            n => n.parse().ok().map(|age| AgeLimit { age, unrated }),
        };
    }
    let any = [&kinds.film, &kinds.tv, &kinds.game, &kinds.music, &kinds.book].iter().any(|k| k.is_some());
    l.kinds = any.then_some(kinds);
    let libraries: Vec<(String, bool)> = form
        .0
        .keys()
        .filter_map(|k| k.strip_prefix("library-"))
        .map(|id| (id.to_owned(), form.flag(&format!("library-{id}")).unwrap_or(true)))
        .collect();
    if !libraries.is_empty() {
        l.library_ids = if libraries.iter().all(|(_, on)| *on) {
            None
        } else {
            Some(libraries.into_iter().filter(|(_, on)| *on).map(|(id, _)| id).collect())
        };
    }
    if form.0.contains_key("onlyGenres") {
        l.only_genres = listed(form, "onlyGenres");
    }
    if form.0.contains_key("blockedGenres") {
        l.blocked_genres = listed(form, "blockedGenres");
    }
    if form.0.contains_key("blockedTags") {
        l.blocked_tags = listed(form, "blockedTags");
    }
}

/// The modules' own switches a form was sent with. One that isn't plainly on is off.
fn module_switches(form: &Form<'_>) -> Vec<ModuleSwitchChoice> {
    let named = form.0.keys().filter_map(|k| Some((k, k.strip_prefix(wms_admin_screens::SWITCH)?)));
    named.map(|(k, id)| ModuleSwitchChoice { id: id.to_owned(), off: form.flag(k) != Some(true) }).collect()
}

/// What a profile can do, from the form: a switch for each thing, the channels and leaving the profile.
fn can_do(l: &mut Limits, form: &Form<'_>) -> Result<(), Problem> {
    let mut off: Vec<String> =
        l.off.iter().flatten().filter_map(|f| serde_json::to_value(f).ok()?.as_str().map(str::to_owned)).collect();
    for (k, _) in form.0.iter().filter(|(k, _)| k.starts_with("feature-")) {
        let feature = &k["feature-".len()..];
        let on = form.flag(k).unwrap_or(true);
        off.retain(|f| f != feature);
        if !on {
            off.push(feature.to_owned());
        }
    }
    off.sort_unstable();
    off.dedup();
    let off: Vec<LimitFeature> =
        off.into_iter().map(|f| serde_json::from_value(Value::String(f))).collect::<Result<_, _>>().map_err(|e| {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
                .detail(e.to_string())
        })?;
    l.off = (!off.is_empty()).then_some(off);
    if let (Some(library), Some(tuner)) = (form.flag("libraryChannels"), form.flag("tunerChannels")) {
        l.channels = (!(library && tuner)).then_some(ChannelLimit { library, tuner });
    }
    if let Some(day) = form.text("lastDay") {
        l.last_day = (!day.is_empty()).then_some(day);
    }
    if let Some(kept) = form.flag("keptOnDevice") {
        l.kept_on_device = kept.then_some(true);
    }
    Ok(())
}

/// Screen time, from the form: how long each day, and the hours.
fn time(l: &mut Limits, form: &Form<'_>) {
    let mut t = l.time.clone().unwrap_or_default();
    let minutes = |key: &str| form.int(key).and_then(|m| i32::try_from(m).ok()).filter(|m| *m > 0);
    if form.0.contains_key("schoolDayMinutes") {
        t.school_day_minutes = minutes("schoolDayMinutes");
    }
    if form.0.contains_key("weekendMinutes") {
        t.weekend_minutes = minutes("weekendMinutes");
    }
    if form.0.contains_key("episodesADay") {
        t.episodes_a_day = minutes("episodesADay");
    }
    for (key, slot) in
        [("from", &mut t.from), ("schoolNightUntil", &mut t.school_night_until), ("weekendUntil", &mut t.weekend_until)]
    {
        if form.0.contains_key(key) {
            *slot = form.typed(key).map(|v| v.trim().chars().take(5).collect());
        }
    }
    let empty = t.school_day_minutes.is_none()
        && t.weekend_minutes.is_none()
        && t.from.is_none()
        && t.school_night_until.is_none()
        && t.weekend_until.is_none()
        && t.episodes_a_day.is_none();
    l.time = (!empty).then_some(t);
}
