// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What is said about a module beside its own entry: which modules it is built on and which are built on it, by the
//! installed manifests, and the pictures a store's catalogue has of it.

use std::collections::{BTreeMap, BTreeSet};

use witty_hostkit::catalog::{Picture, resolve};

use crate::{Error, Modules};

/// The modules one is built on, and those built on it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Related {
    /// The ids of the modules it depends on.
    pub built_on: Vec<String>,
    /// The ids of the installed modules that depend on it.
    pub used_by: Vec<String>,
}

/// One picture of a module in a store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shot {
    /// Its address, on the store's own host.
    pub url: String,
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// What it shows, when the catalogue says.
    pub caption: Option<String>,
}

/// The address of a picture, when it is an https one on the host of the store's catalogue.
fn own(catalog: &str, reference: &str) -> Option<String> {
    let at = resolve(catalog, reference)?;
    let (store, picture) = (url::Url::parse(catalog).ok()?, url::Url::parse(&at).ok()?);
    let same = picture.scheme() == "https"
        && picture.host_str() == store.host_str()
        && picture.port_or_known_default() == store.port_or_known_default();
    same.then_some(at)
}

fn shot(catalog: &str, p: &Picture) -> Option<Shot> {
    Some(Shot {
        url: own(catalog, &p.url)?,
        width: p.width,
        height: p.height,
        caption: p.extra.get("caption").and_then(serde_json::Value::as_str).map(str::to_owned),
    })
}

impl Modules {
    /// How the installed modules are built on each other, by id. A module depends on what its manifest requires, and
    /// on the installed providers of a shared feature it can't do without.
    pub async fn related(&self) -> Result<BTreeMap<String, Related>, Error> {
        let manifests = self
            .list()
            .await?
            .into_iter()
            .filter_map(|m| self.manifest(&m.id, &m.version).ok().map(|manifest| (m.id, manifest)))
            .collect::<Vec<_>>();
        let mut all: BTreeMap<String, Related> = BTreeMap::new();
        for (id, manifest) in &manifests {
            let mut on: BTreeSet<String> = manifest.requires.keys().cloned().collect();
            for wanted in manifest.uses.iter().filter(|u| !u.optional) {
                let providers = manifests.iter().filter(|(_, m)| m.provides.iter().any(|p| p.name == wanted.name));
                on.extend(providers.map(|(other, _)| other.clone()));
            }
            on.remove(id);
            for other in &on {
                all.entry(other.clone()).or_default().used_by.push(id.clone());
            }
            all.entry(id.clone()).or_default().built_on = on.into_iter().collect();
        }
        all.values_mut().for_each(|r| r.used_by.sort());
        Ok(all)
    }

    /// The pictures each store has of each of its modules, by (store, module).
    pub async fn screenshots(&self) -> Result<BTreeMap<(String, String), Vec<Shot>>, Error> {
        let mut all = BTreeMap::new();
        for (store, catalog) in self.catalogs().await? {
            for m in &catalog.modules {
                let shots: Vec<Shot> = m.screenshots.iter().filter_map(|p| shot(&store.url, p)).collect();
                if !shots.is_empty() {
                    all.insert((store.id.clone(), m.id.clone()), shots);
                }
            }
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::own;

    #[test]
    fn a_picture_is_on_the_stores_own_host() {
        let catalog = "https://store.example/v7/catalog.json";
        assert_eq!(own(catalog, "shots/a.png").as_deref(), Some("https://store.example/v7/shots/a.png"));
        assert!(own(catalog, "https://elsewhere.example/a.png").is_none());
        assert!(own(catalog, "http://store.example/a.png").is_none());
    }
}
