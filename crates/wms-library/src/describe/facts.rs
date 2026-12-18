// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Network facts for shows scanned before channels existed (LIB-127): the services are asked about only those shows,
//! without rescanning, and a show that gets no answer is not asked again.

use serde_json::Value;
use wms_metadata::Source;
use wms_metadata::lookups::FactsProgress;
use wms_metadata::merge::TitleKind;

use super::run::read_inputs;
use super::{Sources, local, store};
use crate::{Error, Library};

impl Library {
    /// How the fill is doing, for this library instance.
    pub fn network_facts_progress(&self) -> FactsProgress {
        self.state.facts.lock().map(|p| *p).unwrap_or_default()
    }

    fn update_facts(&self, f: impl FnOnce(&mut FactsProgress)) {
        if let Ok(mut p) = self.state.facts.lock() {
            f(&mut p);
        }
    }

    /// Fills the network and air time of shows that have none, from the service each is matched with (or, for one
    /// with no match, by its name). Returns `(asked, found)`. A show that has no answer is marked, so it isn't asked
    /// again; one already carrying a network, or one a person owns, is left alone.
    pub async fn fill_network_facts(&self, library: i64, s: &Sources) -> Result<(u64, u64), Error> {
        {
            let mut p = self.state.facts.lock().map_err(|_| Error::invalid("library", "Already running."))?;
            if p.running {
                return Err(Error::invalid("library", "The network facts are already being filled in."));
            }
            *p = FactsProgress { running: true, ..FactsProgress::default() };
        }
        let r = self.fill_inner(library, s).await;
        self.update_facts(|p| p.running = false);
        r
    }

    async fn fill_inner(&self, library: i64, s: &Sources) -> Result<(u64, u64), Error> {
        let ids: Vec<i64> = self
            .db
            .read(move |c| {
                let mut stmt = c.prepare(
                    "SELECT i.id FROM items i LEFT JOIN item_meta m ON m.item_id = i.id
                     WHERE i.library_id = ?1 AND i.kind = 'show' AND i.missing = 0
                       AND coalesce(m.facts_asked, 0) = 0 AND coalesce(json_extract(i.extra, '$.network'), '') = ''
                       AND coalesce(m.mode, 'auto') != 'none'",
                )?;
                Ok::<_, Error>(stmt.query_map([library], |r| r.get(0))?.collect::<Result<_, _>>()?)
            })
            .await?;
        self.update_facts(|p| p.total = ids.len() as u64);
        let (mut asked, mut found) = (0, 0);
        for id in ids {
            let inp = Box::pin(self.db.read(move |c| read_inputs(c, id))).await?;
            if inp.title.state.kind != TitleKind::Show {
                continue;
            }
            let provider: Option<(Source, String)> = inp.title.state.provider.clone();
            let facts = s
                .meta
                .lookup_facts(inp.lib.lib, provider.as_ref(), inp.title.state.field("title"), inp.file_year)
                .await;
            asked += 1;
            let country = inp.lib.country.clone();
            let got = self
                .db
                .write(move |tx| {
                    let mut t = store::load(tx, id)?;
                    t.facts_asked = true;
                    let mut got = false;
                    if let Some(d) = &facts {
                        let src = d.source.clone().unwrap_or(Source::Other(String::new()));
                        let mut network = t.state.field("network").to_string();
                        let mut days: Vec<String> = vec![];
                        let mut time = String::new();
                        got = wms_metadata::Sources::merge_network_facts(&mut network, &mut days, &mut time, d);
                        if !network.is_empty() {
                            local::put(&mut t.state, "network", &network, &src);
                        }
                        if !d.status.is_empty() {
                            local::put(&mut t.state, "status", &d.status, &src);
                        }
                        if !days.is_empty() || !time.is_empty() {
                            t.extra.insert("airDays".into(), Value::from(days));
                            t.extra.insert("airTime".into(), Value::from(time));
                        }
                    }
                    store::save(tx, &mut t, &country)?;
                    Ok::<_, Error>(got)
                })
                .await?;
            if got {
                found += 1;
                self.update_facts(|p| p.found += 1);
            }
            self.update_facts(|p| p.done += 1);
        }
        Ok((asked, found))
    }
}
