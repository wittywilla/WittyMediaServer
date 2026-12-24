// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a person chose for themself about watching and playing. It follows them to every device: the player reads it,
//! and nobody else can set it for them.

use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{Core, Error, Viewer};

/// Where the choices are kept in an account's interface document. The apps can't write it there.
pub(crate) const KEY: &str = "preferences";

/// What the player skips without being asked. Nothing, until the person says so, except what a video's own file says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[allow(missing_docs)]
pub struct AutoSkip {
    pub intros: bool,
    pub recaps: bool,
    pub credits: bool,
    pub adverts: bool,
    pub previews: bool,
    pub others: bool,
    /// Skip the parts a video's own file says to skip.
    pub as_file_says: bool,
}

impl Default for AutoSkip {
    fn default() -> Self {
        AutoSkip {
            intros: false,
            recaps: false,
            credits: false,
            adverts: false,
            previews: false,
            others: false,
            as_file_says: true,
        }
    }
}

/// What the player does at a part marked as holding something.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum ContentAct {
    #[default]
    Off,
    Warn,
    Mute,
    Skip,
}

/// What to do about one kind of content, and from how strong a mark: 1 mild, 2 moderate, 3 strong. A mark that
/// doesn't say how strong it is always counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContentFilter {
    /// What is done.
    pub action: ContentAct,
    /// The mildest strength it is done for.
    pub from: u8,
}

impl Default for ContentFilter {
    fn default() -> Self {
        ContentFilter { action: ContentAct::Off, from: 1 }
    }
}

/// What to do about each kind of content.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[allow(missing_docs)]
pub struct ContentFilters {
    pub violence: ContentFilter,
    pub language: ContentFilter,
    pub nudity: ContentFilter,
    pub sex: ContentFilter,
    pub drugs: ContentFilter,
    pub frightening: ContentFilter,
    pub flashing: ContentFilter,
    pub discrimination: ContentFilter,
    pub other: ContentFilter,
}

impl ContentFilters {
    fn strengths_are_real(&self) -> bool {
        [
            self.violence,
            self.language,
            self.nudity,
            self.sex,
            self.drugs,
            self.frightening,
            self.flashing,
            self.discrimination,
            self.other,
        ]
        .iter()
        .all(|f| (1..=3).contains(&f.from))
    }
}

/// The choice only an adult makes: a Kids or Guest profile's is made by whoever looks after it.
const FILTERS: &str = "contentFilters";

/// Which of a game's names to show.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum GameTitles {
    #[default]
    Romanized,
    Native,
    English,
    Both,
}

/// What is shown of an episode someone hasn't started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Spoilers {
    /// Everything.
    #[default]
    Shown,
    /// No picture of it, and no summary.
    Hidden,
    /// Nor its name.
    NamesToo,
}

/// A person's choices, each at its default until they change it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[allow(missing_docs)]
pub struct Preferences {
    pub auto_skip: AutoSkip,
    pub content_filters: ContentFilters,
    pub game_titles: GameTitles,
    /// Moving pictures behind music.
    pub canvases: bool,
    pub poster_tilt: bool,
    pub key_legend: bool,
    pub legal_notes: bool,
    pub activity_button: bool,
    pub spoilers: Spoilers,
    /// Whether others here may count them in when they look for something to watch, and mark what they watched together.
    pub together: bool,
    /// The version of a server update to say nothing more about.
    pub update_later: String,
    /// After how many episodes played by themselves, with nothing pressed, the player asks whether anyone is still
    /// watching. 0 is never.
    pub still_watching: u8,
}

impl Default for Preferences {
    fn default() -> Self {
        Preferences {
            auto_skip: AutoSkip::default(),
            content_filters: ContentFilters::default(),
            game_titles: GameTitles::default(),
            canvases: true,
            poster_tilt: true,
            key_legend: true,
            legal_notes: true,
            activity_button: true,
            spoilers: Spoilers::default(),
            together: false,
            update_later: String::new(),
            still_watching: 3,
        }
    }
}

/// Puts what is given over what is kept, one level into the groups, so that two devices changing different things both
/// keep their change.
fn put_over(kept: &mut Map<String, Value>, change: Map<String, Value>) {
    for (key, value) in change {
        match (kept.get_mut(&key), value) {
            (Some(Value::Object(under)), Value::Object(over)) => put_over(under, over),
            (_, value) => {
                kept.insert(key, value);
            }
        }
    }
}

/// The account is one this person looks after, and not an adult's.
fn young(c: &rusqlite::Connection, viewer: &Viewer, id: i64) -> Result<(), Error> {
    match crate::accounts::looked_after(c, viewer, id)?.role.is_adult() {
        true => Err(Error::NotAllowed("An adult chooses their own content filters.")),
        false => Ok(()),
    }
}

fn read(ui: &Map<String, Value>) -> Preferences {
    ui.get(KEY).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
}

impl Preferences {
    /// The choices in what is kept of an account's looks (`accounts.ui`), for whoever is reading the database already.
    pub fn of_ui(ui: &str) -> Preferences {
        serde_json::from_str(ui).map(|ui| read(&ui)).unwrap_or_default()
    }
}

impl Core {
    /// The people this one may count in when watching together: those who said yes to it, and the profiles they look
    /// after. Never one whose account has ended or whose choices or limits can't be read. By name.
    pub async fn watches_with(&self, viewer: &Viewer) -> Result<Vec<Viewer>, Error> {
        if !viewer.account.role.is_adult() {
            return Ok(Vec::new());
        }
        let asking = viewer.clone();
        let read_all = self.inner.db.read(move |c| {
            let sql = "SELECT id, ui FROM accounts WHERE id <> ?1 ORDER BY name_key";
            let rows: Vec<(i64, String)> = c
                .prepare_cached(sql)?
                .query_map([asking.account.id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?;
            let willing = |ui: &str| {
                serde_json::from_str::<Map<String, Value>>(ui)
                    .ok()
                    .and_then(|ui| ui.get(KEY)?.get("together")?.as_bool())
                    .unwrap_or(false)
            };
            let mut ids = Vec::new();
            for (id, ui) in rows {
                // Someone grown up decides for themself, whoever runs the server.
                let theirs = crate::accounts::looked_after(c, &asking, id).is_ok_and(|a| !a.role.is_adult());
                if theirs || willing(&ui) {
                    ids.push(id);
                }
            }
            Ok::<_, Error>(ids)
        });
        let mut people = Vec::new();
        for id in read_all.await? {
            match self.viewer_for(id).await {
                Ok(Some(v)) => people.push(v),
                Ok(None) => {}
                Err(error) => tracing::warn!(account = id, %error, "an account was left out of watching together"),
            }
        }
        Ok(people)
    }

    /// What the person signed in chose.
    pub async fn my_preferences(&self, viewer: &Viewer) -> Result<Preferences, Error> {
        Ok(read(&self.my_ui(viewer).await?))
    }

    /// Changes the choices that are given and leaves the others. Only what someone chose is kept, so a default can
    /// change for everyone who left it alone. Says what the choices are now.
    pub async fn change_my_preferences(
        &self,
        viewer: &Viewer,
        change: Map<String, Value>,
    ) -> Result<Preferences, Error> {
        // A guest's account is whoever is visiting, so it keeps nothing, and agrees to nothing for the next one.
        if viewer.account.role == crate::Role::Guest {
            return Err(Error::NotAllowed("A guest can't keep choices."));
        }
        // What a child may see is not the child's to choose. Refused whole, whatever the change holds.
        if change.contains_key(FILTERS) && !viewer.account.role.is_adult() {
            return Err(Error::NotAllowed("Whoever looks after this profile chooses its content filters."));
        }
        self.keep_choices(viewer.account.id, change).await
    }

    /// The content filters of a Kids or Guest profile this person looks after.
    pub async fn content_filters_of(&self, viewer: &Viewer, id: i64) -> Result<ContentFilters, Error> {
        let asking = viewer.clone();
        let read_one = self.inner.db.read(move |c| {
            young(c, &asking, id)?;
            let ui: String = c.query_row("SELECT ui FROM accounts WHERE id = ?1", [id], |r| r.get(0))?;
            Ok::<_, Error>(Preferences::of_ui(&ui).content_filters)
        });
        read_one.await
    }

    /// Changes the content filters of a Kids or Guest profile this person looks after. An adult's are their own.
    pub async fn set_content_filters(
        &self,
        viewer: &Viewer,
        id: i64,
        change: Map<String, Value>,
    ) -> Result<ContentFilters, Error> {
        let asking = viewer.clone();
        self.inner.db.read(move |c| young(c, &asking, id)).await?;
        let change = Map::from_iter([(FILTERS.to_owned(), Value::Object(change))]);
        Ok(self.keep_choices(id, change).await?.content_filters)
    }

    /// Puts a change over an account's kept choices. Whoever calls has decided that it may be made.
    async fn keep_choices(&self, id: i64, change: Map<String, Value>) -> Result<Preferences, Error> {
        let write = self.inner.db.write(move |tx| {
            let text: String = tx.query_row("SELECT ui FROM accounts WHERE id = ?1", [id], |r| r.get(0))?;
            let mut ui: Map<String, Value> = serde_json::from_str(&text).unwrap_or_default();
            let mut kept = match ui.remove(KEY) {
                Some(Value::Object(kept)) => kept,
                _ => Map::new(),
            };
            put_over(&mut kept, change);
            let now: Preferences = serde_json::from_value(Value::Object(kept.clone()))
                .map_err(|e| Error::invalid("", format!("That isn't a choice there is: {e}.")))?;
            if !now.content_filters.strengths_are_real() {
                return Err(Error::invalid("", "A strength is 1, 2 or 3."));
            }
            ui.insert(KEY.into(), Value::Object(kept));
            let text = serde_json::to_string(&ui).map_err(|e| Error::Kept(e.to_string()))?;
            tx.execute("UPDATE accounts SET ui = ?1 WHERE id = ?2", params![text, id])?;
            Ok::<_, Error>(now)
        });
        let now = write.await?;
        self.account_changed(id);
        Ok(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_change_goes_into_the_groups_and_leaves_the_rest() {
        let mut kept = json!({"autoSkip": {"intros": true}, "canvases": false}).as_object().cloned().expect("object");
        let change = json!({"autoSkip": {"credits": true}, "gameTitles": "both"});
        put_over(&mut kept, change.as_object().cloned().expect("object"));
        let ui = Map::from_iter([(KEY.to_owned(), Value::Object(kept))]);
        let now = read(&ui);
        assert!(now.auto_skip.intros && now.auto_skip.credits && now.auto_skip.as_file_says);
        assert!(!now.canvases && now.poster_tilt);
        assert_eq!(now.game_titles, GameTitles::Both);
    }

    #[test]
    fn nothing_kept_or_something_unreadable_is_the_defaults() {
        assert_eq!(read(&Map::new()), Preferences::default());
        let ui = json!({"preferences": {"gameTitles": 4}}).as_object().cloned().expect("object");
        assert_eq!(read(&ui), Preferences::default());
    }
}
