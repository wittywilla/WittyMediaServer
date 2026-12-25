// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Morning music: due once on the days it was chosen for, and only of songs its person may play.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};

use jiff::civil::DateTime;
use wms_core::{Core, Origin};
use wms_db::Db;
use wms_library::{Error, Library, Morning, MorningDays};

const HERE: Origin =
    Origin { address: IpAddr::V4(Ipv4Addr::LOCALHOST), here: true, home: true, secure: false, proxied: false };

fn at(s: &str) -> DateTime {
    s.parse().unwrap()
}

#[tokio::test]
async fn it_is_due_once_on_its_days() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let made = core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await;
    let owner = made.unwrap().account.id;
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    let write = db.write(|tx| {
        tx.execute_batch(
            "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Music', 'music', 0);
             INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at, parent_id) VALUES
               (1, 1, 'artist', 'a', 'Made up', 'made up', 0, 0, NULL), (2, 1, 'album', 'b', 'Album', 'album', 0, 0, 1),
               (3, 1, 'track', 'c', 'One', 'one', 0, 0, 2), (4, 1, 'track', 'd', 'Two', 'two', 0, 0, 2);",
        )?;
        Ok::<_, wms_db::Error>(())
    });
    write.await.unwrap();
    let viewer = core.viewer_for(owner).await.unwrap().unwrap();
    assert_eq!(library.morning_songs(&viewer, "title:2").await.unwrap().len(), 2);
    assert!(library.morning_songs(&viewer, "title:99").await.unwrap().is_empty());

    let mine = Morning {
        on: true,
        at: 7 * 60,
        days: MorningDays::Week,
        device: "d1".into(),
        device_name: "Kitchen".into(),
        play: "title:2".into(),
        ..Morning::default()
    };
    // Something without songs, and no device, are refused at their own fields.
    let nothing = Morning { play: "title:99".into(), ..mine.clone() };
    let refused = library.keep_morning(&viewer, nothing, at("2026-12-25T06:00:00")).await;
    assert!(matches!(refused, Err(Error::Invalid { field, .. }) if field == "play"));
    let nowhere = Morning { device: String::new(), ..mine.clone() };
    let refused = library.keep_morning(&viewer, nowhere, at("2026-12-25T06:00:00")).await;
    assert!(matches!(refused, Err(Error::Invalid { field, .. }) if field == "device"));

    // Kept on a Friday before its time: due at seven, once, and not on Saturday; on Monday again.
    library.keep_morning(&viewer, mine.clone(), at("2026-12-25T06:00:00")).await.unwrap();
    assert_eq!(library.morning(&viewer).await.unwrap(), mine);
    let due = async |t: &str| library.mornings_due(at(t)).await.unwrap().len();
    assert_eq!(due("2026-12-25T06:59:00").await, 0);
    assert_eq!(due("2026-12-25T07:00:20").await, 1);
    assert_eq!(due("2026-12-25T07:00:40").await, 0);
    assert_eq!(due("2026-12-26T07:00:00").await, 0);
    // A server that comes back at noon doesn't play it then.
    assert_eq!(due("2026-12-28T12:00:00").await, 0);
    assert_eq!(due("2026-12-29T07:03:00").await, 1);

    // Kept a minute after its time: not at once, but the next day.
    library.keep_morning(&viewer, mine, at("2026-12-30T07:01:00")).await.unwrap();
    assert_eq!(due("2026-12-30T07:02:00").await, 0);
    assert_eq!(due("2026-12-31T07:00:00").await, 1);
}
