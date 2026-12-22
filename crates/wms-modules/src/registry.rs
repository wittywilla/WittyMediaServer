// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which of the modules that are on can be in use, by the shared features they offer and need: one module offers a
//! feature at a time, and a module that needs one waits until a module in use offers it in a version it can use. What
//! is held back runs nothing, says why to an administrator, and starts by itself once what it needs is there.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::PoisonError,
};

use witty_manifest::{Manifest, Provide};

use crate::{Error, Modules, Row, channels, granted, rows};

/// The feature `name` as a module with these grants offers it, if it does.
pub(crate) fn offered<'a>(m: &'a Manifest, grants: &[String], name: &str) -> Option<&'a Provide> {
    offers(m, grants).find(|p| p.name == name)
}

/// The features a module offers and was allowed to.
fn offers<'a>(m: &'a Manifest, grants: &[String]) -> impl Iterator<Item = &'a Provide> {
    let allowed = |p: &&Provide| {
        let process = if p.process.is_empty() { m.main().unwrap_or("main") } else { &p.process };
        granted(m, process, grants).iter().any(|c| c == "features.provide")
    };
    m.provides.iter().filter(allowed)
}

/// Whether a feature a module offers is in a range. No range is any version, and one that is a date is by the line of
/// the module.
pub(crate) fn fits(range: &str, by: &Manifest, offered: &Provide) -> bool {
    range.is_empty() || channels::range_fits(range, &offered.version, by.said_line())
}

/// A module that is on, and what it was allowed.
pub(crate) struct On {
    pub(crate) manifest: Manifest,
    pub(crate) grants: Vec<String>,
}

/// Which of these modules, in order, are held back, and why. The first to offer a feature keeps it.
pub(crate) fn held_back(on: &[On]) -> BTreeMap<String, String> {
    let mut held: BTreeMap<String, String> = BTreeMap::new();
    // Holding one back can take away what another needs, so it's worked out until nothing changes: at most once for
    // each module.
    loop {
        let mut in_use: HashMap<&str, (&Manifest, &Provide)> = HashMap::new();
        let mut now = None;
        let used = || on.iter().filter(|m| !held.contains_key(&m.manifest.id));
        for m in used() {
            let other = offers(&m.manifest, &m.grants).find_map(|p| in_use.get(p.name.as_str()).map(|(o, _)| (p, *o)));
            if let Some((p, other)) = other {
                let why = format!("{} offers {}, and only one module can: turn one of them off", other.name, p.name);
                now = Some((m.manifest.id.clone(), why));
                break;
            }
            in_use.extend(offers(&m.manifest, &m.grants).map(|p| (p.name.as_str(), (&m.manifest, p))));
        }
        if now.is_none() {
            now = used().find_map(|m| {
                let why = m.manifest.uses.iter().filter(|u| !u.optional).find_map(|u| {
                    let needs = format!("needs {} {}", u.name, u.range);
                    match in_use.get(u.name.as_str()) {
                        Some((by, p)) if fits(&u.range, by, p) => None,
                        Some((by, p)) => Some(format!("{needs}, and {} offers {}", by.name, p.version)),
                        None => Some(format!("{}, which no module in use offers", needs.trim_end())),
                    }
                });
                why.map(|why| (m.manifest.id.clone(), why))
            });
        }
        match now {
            Some((id, why)) => held.insert(id, why),
            None => return held,
        };
    }
}

impl Modules {
    /// Refuses to turn a module on that offers what another in use offers: the administrator chooses which to keep.
    pub(crate) fn check_offers(&self, m: &Manifest, grants: &[String]) -> Result<(), Error> {
        let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
        for other in running.values().filter(|o| o.manifest.id != m.id) {
            if let Some(p) = offers(m, grants).find(|p| offered(&other.manifest, &other.grants, &p.name).is_some()) {
                let (name, other) = (&m.name, &other.manifest.name);
                return Err(Error::Invalid(format!(
                    "{other} offers {}, and only one module can. Turn {other} off to use {name}.",
                    p.name
                )));
            }
        }
        Ok(())
    }

    /// Why a module that is on is held back, if it is.
    pub(crate) fn held(&self, id: &str) -> Option<String> {
        self.0.held.lock().unwrap_or_else(PoisonError::into_inner).get(id).cloned()
    }

    /// Starts and stops modules until those that run are those that are on and not held back. Called whenever a module
    /// was turned on or off, installed or removed. Gives why modules couldn't start.
    pub(crate) async fn settle(&self) -> Result<BTreeMap<String, Error>, Error> {
        self.settle_but(&BTreeSet::new()).await
    }

    /// The same, leaving modules out that start later.
    pub(crate) async fn settle_but(&self, later: &BTreeSet<String>) -> Result<BTreeMap<String, Error>, Error> {
        // With no server running nothing is started, and nothing is told anything either.
        if self.0.still {
            return Ok(BTreeMap::new());
        }
        // One at a time: each looks at what the one before did.
        let _turn = self.0.settling.lock().await;
        let mut all: Vec<(Row, On)> = Vec::new();
        let mut failed = BTreeMap::new();
        for row in self.0.db.read(|c| rows(c, None)).await? {
            if !row.enabled {
                continue;
            }
            match self.manifest(&row.id, &row.version) {
                Ok(manifest) => {
                    let grants = row.grants.clone();
                    all.push((row, On { manifest, grants }));
                }
                Err(error) => {
                    tracing::warn!(module = row.id, %error, "a module that is on couldn't start");
                    failed.insert(row.id, error);
                }
            }
        }
        let (all, on): (Vec<Row>, Vec<On>) = all.into_iter().unzip();
        let held = held_back(&on);
        *self.0.held.lock().unwrap_or_else(PoisonError::into_inner) = held.clone();
        for (id, why) in &held {
            tracing::info!(module = id, why, "a module is held back");
        }
        let stays = |id: &String| all.iter().any(|r| r.id == *id) && !held.contains_key(id);
        let stopped: Vec<String> = {
            let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
            running.keys().filter(|id| !stays(id)).cloned().collect()
        };
        for id in stopped {
            self.halt(&id).await;
        }
        if self.0.still {
            // Nothing runs, so nothing hears that it's on either. The server settles it when it starts.
            return Ok(failed);
        }
        for row in all.iter().filter(|r| !held.contains_key(&r.id) && !later.contains(&r.id)) {
            let runs = self.0.running.read().unwrap_or_else(PoisonError::into_inner).contains_key(&row.id);
            if runs {
                continue;
            }
            let started = async {
                let now = self.manifest(&row.id, &row.version)?;
                if !self.runs_here(&now, &self.accepted(&row.id).await?) {
                    return Err(Error::Invalid(format!("version {} isn't made for this server", row.version)));
                }
                self.may_stay(&row.id).await?;
                self.launch(row).await?;
                self.welcome(&row.id, &row.version).await
            };
            let started = started.await;
            {
                let mut refused = self.0.refused.lock().unwrap_or_else(PoisonError::into_inner);
                match &started {
                    Err(e @ (Error::Unboxed(_) | Error::Damaged(_))) => {
                        refused.insert(row.id.clone(), e.told().unwrap_or_default())
                    }
                    _ => refused.remove(&row.id),
                };
            }
            if let Err(error) = started {
                tracing::warn!(module = row.id, %error, "a module that is on couldn't start");
                failed.insert(row.id.clone(), error);
                self.halt(&row.id).await;
            }
        }
        Ok(failed)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn on(id: &str, offers: &[(&str, &str)], uses: &[(&str, &str, bool)]) -> On {
        let provides: Vec<_> =
            offers.iter().map(|(n, v)| json!({"name": n, "version": v, "contract": "c.json"})).collect();
        let uses: Vec<_> = uses.iter().map(|(n, r, o)| json!({"name": n, "range": r, "optional": o})).collect();
        let features: Vec<_> = offers.iter().map(|(n, _)| n).collect();
        let manifest = serde_json::from_value(json!({
            "id": id, "name": id.to_uppercase(), "version": "1.0.0",
            "permissions": [{"capability": "features.provide", "why": "To offer it.", "features": features}],
            "processes": {"main": {"permissions": ["features.provide"]}},
            "provides": provides, "uses": uses,
        }));
        On { manifest: manifest.unwrap(), grants: vec!["features.provide".into()] }
    }

    #[test]
    fn one_module_offers_a_feature_and_who_needs_it_waits() {
        let none = |all: &[On]| assert_eq!(held_back(all), BTreeMap::new());
        let why = |all: &[On]| held_back(all).into_iter().map(|(id, w)| format!("{id}: {w}")).collect::<Vec<_>>();
        none(&[]);
        none(&[on("a", &[], &[("maths.add", ">=1.0.0", false)]), on("b", &[("maths.add", "1.2.0")], &[])]);
        none(&[on("a", &[], &[("maths.add", ">=1.0.0", true)])]);
        assert_eq!(
            why(&[on("a", &[], &[("maths.add", ">=1.0.0", false)])]),
            ["a: needs maths.add >=1.0.0, which no module in use offers"]
        );
        assert_eq!(
            why(&[on("a", &[], &[("maths.add", ">=2.0.0", false)]), on("b", &[("maths.add", "1.2.0")], &[])]),
            ["a: needs maths.add >=2.0.0, and B offers 1.2.0"]
        );
        let two = [on("a", &[("maths.add", "1.0.0")], &[]), on("b", &[("maths.add", "1.2.0")], &[])];
        assert_eq!(why(&two), ["b: A offers maths.add, and only one module can: turn one of them off"]);
    }

    #[test]
    fn what_is_held_back_offers_nothing() {
        // c needs what b offers, and b waits for something nobody offers.
        let chain = [
            on("b", &[("two", "1.0.0")], &[("one", ">=1.0.0", false)]),
            on("c", &[], &[("two", ">=1.0.0", false)]),
            on("d", &[("three", "1.0.0")], &[]),
        ];
        assert_eq!(held_back(&chain).keys().collect::<Vec<_>>(), ["b", "c"]);
        // Two that need each other are both there.
        let round = [
            on("a", &[("one", "1.0.0")], &[("two", ">=1.0.0", false)]),
            on("b", &[("two", "1.0.0")], &[("one", ">=1.0.0", false)]),
        ];
        assert_eq!(held_back(&round), BTreeMap::new());
        // Without the permission nothing is offered, so another may.
        let mut refused = on("a", &[("one", "1.0.0")], &[]);
        refused.grants.clear();
        assert_eq!(held_back(&[refused, on("b", &[("one", "1.0.0")], &[])]), BTreeMap::new());
    }
}
