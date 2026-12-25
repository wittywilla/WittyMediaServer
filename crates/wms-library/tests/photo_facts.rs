// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the camera noted in a photo: read by the scan, read again when the file changes, and told only to who may see it.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::time::Duration;

use wms_core::{AgeLimit, Core, LibraryDraft, LibraryKind, Limits, Viewer};
use wms_db::Db;
use wms_library::{Error, Library, NoHooks, ScanConfig, ScanMode, Scanner};

const HERE: wms_core::Origin = wms_core::Origin {
    address: IpAddr::V4(Ipv4Addr::LOCALHOST),
    here: true,
    home: true,
    secure: false,
    proxied: false,
};

/// A picture lying on its side, made by the camera `model`.
fn photo(path: &Path, model: &str) {
    let mut plain = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(40, 24).write_to(&mut plain, image::ImageFormat::Jpeg).unwrap();
    let plain = plain.into_inner();
    // Two entries: the model (kept behind the list, at 38), and orientation 6.
    let mut notes = b"Exif\0\0II*\0\x08\0\0\0\x02\0".to_vec();
    notes.extend_from_slice(&[0x10, 0x01, 2, 0]);
    notes.extend_from_slice(&u32::try_from(model.len() + 1).unwrap().to_le_bytes());
    notes.extend_from_slice(&[38, 0, 0, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0]);
    notes.extend_from_slice(model.as_bytes());
    notes.push(0);
    let length = u16::try_from(notes.len() + 2).unwrap().to_be_bytes();
    std::fs::write(path, [&plain[..2], &[0xFF, 0xE1], &length, &notes, &plain[2..]].concat()).unwrap();
}

async fn scan(s: &Scanner, library: i64) {
    s.start(library, ScanMode::Changes).await.unwrap();
    for _ in 0..1500 {
        if !s.running(library) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the scan never ended");
}

async fn models(db: &Db) -> Vec<Option<String>> {
    db.read(|c| {
        let mut q = c.prepare("SELECT model FROM photo_facts ORDER BY item_id")?;
        let rows = q.query_map([], |r| r.get(0))?;
        Ok::<_, Error>(rows.collect::<Result<Vec<_>, _>>()?)
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn the_scan_reads_each_photo_and_only_who_may_see_it_is_told() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let signed =
        core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    let me = core.viewer(&signed.token).await.unwrap().unwrap();
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    let root = dir.path().join("photos");
    std::fs::create_dir_all(&root).unwrap();
    photo(&root.join("harbour.jpg"), "Lantern 3");
    std::fs::write(root.join("junk.jpg"), b"not a picture").unwrap();
    let folders = vec![root.to_string_lossy().into_owned()];
    let draft = LibraryDraft { name: "Photos".into(), kind: LibraryKind::Photos, folders };
    let id = core.create_library(draft).await.unwrap().id;
    let s = Scanner::new(library.clone(), NoHooks, ScanConfig::default());
    scan(&s, id).await;
    // The one that holds nothing is kept as read, too, so it isn't opened at every scan.
    let mut kept = models(&db).await;
    kept.sort();
    assert_eq!(kept, [None, Some("Lantern 3".into())]);

    let item: i64 = db
        .read(|c| {
            Ok::<_, Error>(c.query_row("SELECT item_id FROM photo_facts WHERE model IS NOT NULL", [], |r| r.get(0))?)
        })
        .await
        .unwrap();
    let facts = library.photo_details(&me, item).await.unwrap();
    assert_eq!((facts.model.as_deref(), facts.width, facts.height), (Some("Lantern 3"), Some(24), Some(40)), "turned");
    assert!(facts.size_bytes > 0 && facts.place.is_none());

    // It has no rating, and this person may see none of those.
    let mut kid: Viewer = me.clone();
    kid.limits = Limits { ages: Some(AgeLimit { age: 7, unrated: false }), ..Limits::default() };
    assert!(matches!(library.photo_details(&kid, item).await, Err(Error::NotFound)));
    assert!(matches!(library.photo_details(&me, 999).await, Err(Error::NotFound)));

    // Another picture under the same name is read again.
    photo(&root.join("harbour.jpg"), "Another camera");
    scan(&s, id).await;
    assert!(models(&db).await.contains(&Some("Another camera".into())));
}

#[tokio::test]
async fn photos_are_found_by_who_is_named_in_them() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let signed =
        core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    let me = core.viewer(&signed.token).await.unwrap().unwrap();
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    let root = dir.path().join("photos");
    std::fs::create_dir_all(&root).unwrap();
    for (file, names) in [("one.jpg", vec!["Ada", "Bo"]), ("two.jpg", vec!["ada"]), ("three.jpg", vec![])] {
        photo(&root.join(file), "Lantern 3");
        let mut bytes = std::fs::read(root.join(file)).unwrap();
        let marked: String =
            names.iter().map(|n| format!(r#"<rdf:li mwg-rs:Name="{n}" mwg-rs:Type="Face"/>"#)).collect();
        bytes.extend_from_slice(format!("<x:xmpmeta>{marked}</x:xmpmeta>").as_bytes());
        std::fs::write(root.join(file), bytes).unwrap();
    }
    let folders = vec![root.to_string_lossy().into_owned()];
    let draft = LibraryDraft { name: "Photos".into(), kind: LibraryKind::Photos, folders };
    let id = core.create_library(draft).await.unwrap().id;
    scan(&Scanner::new(library.clone(), NoHooks, ScanConfig::default()), id).await;
    let people = library.photo_people(&me, Some(id)).await.unwrap();
    let said: Vec<_> = people.iter().map(|p| (p.name.to_lowercase(), p.photos)).collect();
    assert_eq!(said, [("ada".to_owned(), 2), ("bo".to_owned(), 1)]);
    let query = |name: &str| wms_library::Browse {
        kinds: vec![wms_library::ItemKind::Photo],
        pictured: Some(name.into()),
        limit: 10,
        ..wms_library::Browse::default()
    };
    assert_eq!(library.browse(&me, query("ADA")).await.unwrap().items.len(), 2);
    assert_eq!(library.browse(&me, query("Bo")).await.unwrap().items.len(), 1);
    assert_eq!(library.photo_details(&me, people[1].newest).await.unwrap().people, ["Ada", "Bo"]);
    // Whoever may not see the photos isn't told who is in them.
    let mut shut = me.clone();
    shut.limits.libraries = Some([999].into_iter().collect());
    assert!(library.photo_people(&shut, None).await.unwrap().is_empty());
}
