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

/// Makes a new database in `folder`, with each area brought to the step `at` names for it (none for an area that isn't
/// named). Nothing is opened for use: the file is closed again, and `folder` isn't locked. A step beyond what the area
/// has is [`Error::Newer`].
pub fn build_at(folder: &Path, areas: &[Area], at: &BTreeMap<String, i64>) -> Result<(), Error> {
    private_folder(folder)?;
    let path = folder.join(FILE);
    private_file(&path)?;
    let mut c = Connection::open(&path)?;
    c.pragma_update(None, "application_id", APPLICATION_ID)?;
    c.pragma_update(None, "journal_mode", "WAL")?;
    prepare(&c)?;
    for area in ordered(areas) {
        let found = at.get(area.name).copied().unwrap_or(0).max(0);
        let known = area.steps.len() as i64;
        if found > known {
            return Err(Error::Newer { area: area.name, found, known });
        }
        // Run even with no steps, so that the table of steps is there.
        migrate::run(&mut c, area.name, &area.steps[..found as usize], None)?;
    }
    Ok(())
}

/// Brings every area of the database in `folder` up to its newest step, the core's first. This is how an older backup
/// is moved forward: its rows were put in at the steps it was made at, and the steps since then run over them.
pub fn bring_up(folder: &Path, areas: &[Area]) -> Result<(), Error> {
    let mut c = Connection::open(folder.join(FILE))?;
    prepare(&c)?;
    for area in ordered(areas) {
        migrate::run(&mut c, area.name, area.steps, None)?;
    }
    Ok(())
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
    fn a_database_is_built_at_the_steps_named_and_brought_up() {
        let dir = tempfile::tempdir().expect("folder");
        let mine = Area::new("mine", &[ONE, TWO]);
        let at = BTreeMap::from([(CORE.to_owned(), core_area().steps.len() as i64), ("mine".to_owned(), 1)]);
        build_at(&dir.path().join("new"), &[mine], &at).expect("built");
        let path = dir.path().join("new").join(FILE);
        let c = Connection::open(&path).expect("open");
        assert_eq!(steps_of(&c, "mine"), 1);
        c.execute("INSERT INTO a (x) VALUES (1)", []).expect("a row at step one");
        drop(c);
        bring_up(&dir.path().join("new"), &[mine]).expect("up");
        let c = Connection::open(&path).expect("open");
        assert_eq!(steps_of(&c, "mine"), 2);
        let y: i64 = c.query_row("SELECT y FROM a", [], |r| r.get(0)).expect("row");
        assert_eq!(y, 7, "the step that came after ran over the row");
    }

    #[test]
    fn an_area_missing_from_the_steps_starts_at_none_and_a_step_too_far_is_refused() {
        let dir = tempfile::tempdir().expect("folder");
        let mine = Area::new("mine", &[ONE]);
        build_at(&dir.path().join("a"), &[mine], &BTreeMap::new()).expect("built");
        let c = Connection::open(dir.path().join("a").join(FILE)).expect("open");
        assert_eq!(steps_of(&c, CORE), 0);
        assert_eq!(steps_of(&c, "mine"), 0);
        let far = BTreeMap::from([("mine".to_owned(), 2)]);
        let refused = build_at(&dir.path().join("b"), &[mine], &far);
        assert!(matches!(refused, Err(Error::Newer { area: "mine", found: 2, known: 1 })));
    }
}
