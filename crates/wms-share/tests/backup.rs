// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Share links in backups: every table has a part, a protected backup carries them, and one without a password
//! leaves them out and can still be restored.

#![allow(clippy::unwrap_used)]

use std::path::Path;

use wms_backup::{Folders, Hooks, Options, StageOptions, TABLE_PARTS};
use wms_db::{Area, Db, rusqlite::Connection};

fn areas() -> Vec<Area> {
    vec![wms_db::core_area(), wms_library::area(), wms_share::area()]
}

/// A data folder with one account, one picture and one link to it.
fn server(data: &Path) -> Folders {
    drop(Db::open(data).unwrap());
    wms_db::bring_up(data, &areas()).unwrap();
    let c = Connection::open(data.join(wms_db::FILE)).unwrap();
    c.execute_batch(
        "INSERT INTO accounts (id, name, name_key, role, password_hash, created_at) VALUES (1, 'a', 'a', 'admin', '', 1);
         INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'P', 'photos', 0);
         INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at)
           VALUES (1, 1, 'photo', 'k', 'T', 't', 0, 0);
         INSERT INTO share_links (id, account_id, secret_hash, kind, title, allow_download, created_at)
           VALUES (1, 1, x'01', 'item', '', 0, 0);
         INSERT INTO share_link_items (link_id, position, item_id) VALUES (1, 0, 1);",
    )
    .unwrap();
    Folders::new(data)
}

fn links_after_a_round_trip(password: Option<&str>) -> (i64, i64) {
    let dir = tempfile::tempdir().unwrap();
    let from = server(&dir.path().join("from"));
    let to = server(&dir.path().join("to"));
    let options = Options {
        folders: Some(from),
        parts: wms_backup::default_parts().iter().map(|s| (*s).into()).collect(),
        password: password.map(Into::into),
        server_version: "0.10.0-test".into(),
        ..Options::default()
    };
    let archive = wms_backup::create(options).unwrap().0;
    let inspected = wms_backup::inspect(&archive, password, &to, &areas(), &Hooks::default()).unwrap();
    let parts = inspected.parts.iter().map(|p| p.id.clone()).collect();
    inspected.stage(&to, &StageOptions { parts, hooks: Hooks::default() }).unwrap();
    drop(inspected);
    let result = wms_backup::apply(&to).unwrap();
    assert!(result.ok, "{}", result.error);
    let c = Connection::open(to.data.join(wms_db::FILE)).unwrap();
    let count = |table: &str| c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap();
    (count("share_links"), count("share_link_items"))
}

#[test]
fn every_share_table_is_in_a_part_of_a_backup() {
    for table in ["share_links", "share_link_items"] {
        assert!(TABLE_PARTS.iter().any(|(t, _)| *t == table), "{table}");
    }
}

#[test]
fn links_come_back_only_from_a_backup_with_a_password() {
    assert_eq!(links_after_a_round_trip(Some("correct horse")), (1, 1));
    assert_eq!(links_after_a_round_trip(None), (0, 0));
}
