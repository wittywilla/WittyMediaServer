// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The areas of the database, and building a database from them without opening a server. A backup that is restored
//! builds its new database this way, so every area's tables are in it, not only the core's.

use std::{collections::BTreeMap, path::Path};

use rusqlite::Connection;

use crate::{APPLICATION_ID, CORE, Error, FILE, migrate, prepare, private_file, private_folder};

/// Fills again what an area derives from its own tables, such as a search index, in a database whose other rows were
/// just put there. A restore calls it, because a derived table is never carried in a backup.
pub type Rebuild = fn(&Connection) -> Result<(), rusqlite::Error>;

/// One area of the database: the tables one crate keeps, and the steps that make them.
#[derive(Debug, Clone, Copy)]
pub struct Area {
    /// The crate's name without `wms-`, such as `library`.
    pub name: &'static str,
    /// The steps from no tables to the newest. A released step never changes.
    pub steps: &'static [&'static str],
    /// Fills a derived table again after a restore. `None` when the area has none that a restore can't rebuild by
    /// itself: a search index that keeps its own copy of the text (`content='table'`) is rebuilt without this.
    pub rebuild: Option<Rebuild>,
}

impl Area {
    /// An area with no derived tables of its own.
    pub const fn new(name: &'static str, steps: &'static [&'static str]) -> Area {
        Area { name, steps, rebuild: None }
    }

    /// The same area, with what fills its derived tables again.
    pub const fn rebuilt_by(self, rebuild: Rebuild) -> Area {
        Area { rebuild: Some(rebuild), ..self }
    }
}

/// The area every server has: accounts, sessions, settings, libraries and tasks.
pub fn core_area() -> Area {
    Area::new(CORE, migrate::STEPS)
}

/// The areas to build, the core's first. Whatever the list says about the core is ignored: the core is always this
/// crate's own.
fn ordered(areas: &[Area]) -> Vec<Area> {
    std::iter::once(core_area()).chain(areas.iter().copied().filter(|a| a.name != CORE)).collect()
}

/// Makes a new database in `folder` with every area at its newest step, the core's first. Nothing is opened for use:
/// the file is closed again, and `folder` isn't locked. A restore puts a backup's rows into one of these, and only a
/// backup whose steps are exactly these is restored.
pub fn build(folder: &Path, areas: &[Area]) -> Result<(), Error> {
    private_folder(folder)?;
    let path = folder.join(FILE);
    private_file(&path)?;
    let mut c = Connection::open(&path)?;
    c.pragma_update(None, "application_id", APPLICATION_ID)?;
    c.pragma_update(None, "journal_mode", "WAL")?;
    prepare(&c)?;
    for area in ordered(areas) {
        migrate::run(&mut c, area.name, area.steps, None)?;
    }
    Ok(())
}

/// The step each area is at in a database this server builds: what a backup's steps must be exactly.
pub fn newest(areas: &[Area]) -> BTreeMap<String, i64> {
    ordered(areas).into_iter().map(|a| (a.name.to_owned(), a.steps.len() as i64)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "CREATE TABLE a (x INTEGER) STRICT;";
    const TWO: &str = "ALTER TABLE a ADD COLUMN y INTEGER NOT NULL DEFAULT 7;";

    fn steps_of(c: &Connection, area: &str) -> i64 {
        c.query_row("SELECT coalesce(max(step), 0) FROM migrations WHERE area = ?1", [area], |r| r.get(0))
            .expect("steps")
    }

    #[test]
    fn a_new_database_has_every_area_at_its_newest_step() {
        let dir = tempfile::tempdir().expect("folder");
        let mine = Area::new("mine", &[ONE, TWO]);
        build(&dir.path().join("new"), &[mine]).expect("built");
        let c = Connection::open(dir.path().join("new").join(FILE)).expect("open");
        assert_eq!(steps_of(&c, CORE), core_area().steps.len() as i64);
        assert_eq!(steps_of(&c, "mine"), 2);
        c.execute("INSERT INTO a (x) VALUES (1)", []).expect("the newest columns are there");
        let id: i32 = c.query_row("PRAGMA application_id", [], |r| r.get(0)).expect("id");
        assert_eq!(id, APPLICATION_ID);
        assert_eq!(
            newest(&[mine]),
            BTreeMap::from([(CORE.to_owned(), core_area().steps.len() as i64), ("mine".to_owned(), 2)])
        );
    }
}
