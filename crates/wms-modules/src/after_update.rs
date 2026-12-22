// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the installed modules mean for setup: the steps they declare, and which of them need a choice after the
//! server was updated.

use std::sync::PoisonError;

use wms_update::post_update::{ModuleChoice, Situation};

use crate::{Error, Modules, Row, rows};

/// A setup step an installed module declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredStep {
    /// The module's id.
    pub module: String,
    /// The module's name.
    pub module_name: String,
    /// The step's id.
    pub step: String,
    /// What it is called.
    pub label: String,
    /// Where to find it once it is put off; empty when the module doesn't say.
    pub later: String,
    /// A step with a new version is to be gone through again.
    pub version: u32,
}

/// An installed module, as a catalogue is asked about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unfit {
    /// Its id.
    pub id: String,
    /// The version installed.
    pub version: String,
    /// Whether that version runs on this server.
    pub fits: bool,
}

/// What a catalogue of modules knows about an installed one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// It can't say.
    Unknown,
    /// A version for this server is ready.
    Ready(String),
    /// It has no version for this server yet.
    NoneYet,
    /// The installed version was taken back, with a replacement when there is one.
    Withdrawn {
        /// The version that replaces it.
        offer: Option<String>,
        /// The publisher's reason.
        why: String,
    },
    /// The module is not accepted, and why.
    Refused(String),
}

/// Where the answers about newer and withdrawn module versions come from.
pub trait Catalogue: Send + Sync {
    /// What it knows about this module. It answers from what it has already looked up.
    fn answer(&self, module: &Unfit) -> Answer;
}

/// A server with no catalogue: nothing is known beyond what is installed.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoCatalogue;

impl Catalogue for NoCatalogue {
    fn answer(&self, _: &Unfit) -> Answer {
        Answer::Unknown
    }
}

/// An installed module that needs a choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeedsChoice {
    /// Its name, or its id when its manifest can't be read.
    pub name: String,
    /// What it needs.
    pub choice: ModuleChoice,
}

const OTHER_VERSION: &str = "It is made for another version of WittyMediaServer.";

/// What the catalogue's answer and the fit of a module come to; `None` when it needs no choice.
fn decide(fits: bool, answer: Answer) -> Option<(Situation, Option<String>, Option<String>)> {
    let why = (!fits).then(|| OTHER_VERSION.to_owned());
    match answer {
        Answer::Withdrawn { offer, why } => Some((Situation::Withdrawn, offer, Some(why))),
        Answer::Refused(why) => Some((Situation::Refused, None, Some(why))),
        _ if fits => None,
        Answer::Ready(offer) => Some((Situation::NeedsUpdate, Some(offer), why)),
        Answer::NoneYet => Some((Situation::NotReady, None, why)),
        Answer::Unknown => Some((Situation::Offline, None, why)),
    }
}

impl Modules {
    /// The setup steps every installed module declares.
    pub async fn setup_steps(&self) -> Result<Vec<DeclaredStep>, Error> {
        let rows = self.0.db.read(|c| rows(c, None)).await?;
        let mut steps = Vec::new();
        for row in rows {
            // One that can't be read declares nothing that could be shown.
            let Ok(manifest) = self.manifest(&row.id, &row.version) else { continue };
            steps.extend(manifest.extends.setup.iter().map(|s| DeclaredStep {
                module: row.id.clone(),
                module_name: manifest.name.clone(),
                step: s.id.clone(),
                label: s.label.clone(),
                later: s.later.clone(),
                version: s.version.max(1),
            }));
        }
        Ok(steps)
    }

    /// The installed modules that need a choice: those this server won't take as they are, and those the catalogue
    /// says were withdrawn or are refused.
    pub async fn needing_choice(&self, catalogue: &dyn Catalogue) -> Result<Vec<NeedsChoice>, Error> {
        let rows = self.0.db.read(|c| rows(c, None)).await?;
        Ok(rows.into_iter().filter_map(|row| self.choice(row, catalogue)).collect())
    }

    fn choice(&self, row: Row, catalogue: &dyn Catalogue) -> Option<NeedsChoice> {
        let manifest = self.manifest(&row.id, &row.version).ok();
        let fits = manifest
            .as_ref()
            .is_some_and(|m| api_fits(&m.api) && witty_manifest::fits(&m.server, &self.0.version) == Some(true));
        let asked = Unfit { id: row.id, version: row.version, fits };
        let (situation, offer, why) = decide(fits, catalogue.answer(&asked))?;
        let name = manifest.map(|m| m.name).unwrap_or_else(|| asked.id.clone());
        Some(NeedsChoice { name, choice: ModuleChoice { id: asked.id, version: asked.version, situation, offer, why } })
    }

    /// Turns a module off and leaves what was agreed to, even when its manifest can't be read any more.
    pub async fn turn_off(&self, id: &str) -> Result<(), Error> {
        let row = id.to_owned();
        let changed = self
            .0
            .db
            .write(move |tx| Ok::<_, Error>(tx.execute("UPDATE modules SET enabled = 0 WHERE id = ?1", [row])?))
            .await?;
        if changed == 0 {
            return Err(Error::NotFound(id.into()));
        }
        self.halt(id).await;
        Ok(())
    }

    /// Takes a module off the server: its package goes, its settings and saved data stay for a later install.
    pub async fn remove(&self, id: &str) -> Result<(), Error> {
        let row = id.to_owned();
        let changed =
            self.0.db.write(move |tx| Ok::<_, Error>(tx.execute("DELETE FROM modules WHERE id = ?1", [row])?)).await?;
        if changed == 0 {
            return Err(Error::NotFound(id.into()));
        }
        self.halt(id).await;
        // The id was in the database, so it is a module's own name and not a way out of the folder.
        match tokio::fs::remove_dir_all(self.0.root.join(id)).await {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// Stops a module's processes and ends what its tokens allow.
    async fn halt(&self, id: &str) {
        let running = self.0.running.write().unwrap_or_else(PoisonError::into_inner).remove(id);
        if let Some(r) = running {
            r.stop().await;
        }
        self.0.signer.revoke(id);
    }
}

/// Whether a module made for this module API runs here: the same major number, and no newer minor one.
fn api_fits(needs: &str) -> bool {
    let number = |s: &str| -> Option<(u64, u64)> {
        let (major, minor) = s.split_once('.').unwrap_or((s, "0"));
        Some((major.parse().ok()?, minor.parse().ok()?))
    };
    number(witty_schemas::API).zip(number(needs)).is_some_and(|(has, needs)| has.0 == needs.0 && has.1 >= needs.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_answer_of_a_catalogue_has_its_situation() {
        let of = |fits, answer| decide(fits, answer).map(|(s, offer, _)| (s, offer));
        let ready = || Answer::Ready("2.0.0".into());
        assert_eq!(of(true, Answer::Unknown), None);
        assert_eq!(of(true, ready()), None, "an ordinary update holds nothing up");
        assert_eq!(of(true, Answer::NoneYet), None);
        assert_eq!(of(false, ready()), Some((Situation::NeedsUpdate, Some("2.0.0".into()))));
        assert_eq!(of(false, Answer::NoneYet), Some((Situation::NotReady, None)));
        assert_eq!(of(false, Answer::Unknown), Some((Situation::Offline, None)));
        let taken_back = Answer::Withdrawn { offer: None, why: "A security problem.".into() };
        assert_eq!(of(true, taken_back), Some((Situation::Withdrawn, None)));
        assert_eq!(of(true, Answer::Refused("Another key.".into())), Some((Situation::Refused, None)));
    }
}
