// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Installing: what is refused, checked, stopped and removed. The real install is proved by
//! `real_demucs`, which is run by hand.

#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::rig;
use wms_config::MachineClass;
use wms_karaoke::download::{Downloader, OnBytes, fetch_pinned};
use wms_karaoke::pins::Pin as Pinned;
use wms_karaoke::{Accel, Error, InstallAnswer};

/// Writes the same bytes for any address; `hang` then never finishes.
struct Fake {
    hang: bool,
    asked: AtomicUsize,
}

impl Downloader for Fake {
    fn download<'a>(
        &'a self,
        _url: &'a str,
        to: &'a Path,
        _max: u64,
        progress: &'a OnBytes<'a>,
    ) -> Pin<Box<dyn Future<Output = wms_karaoke::Result<()>> + Send + 'a>> {
        Box::pin(async move {
            self.asked.fetch_add(1, Ordering::SeqCst);
            std::fs::write(to, "not what was pinned")?;
            progress(5, Some(10));
            if self.hang {
                std::future::pending::<()>().await;
            }
            Ok(())
        })
    }
}

#[tokio::test]
async fn a_file_that_is_not_what_was_pinned_is_not_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let to = tmp.path().join("sub/file");
    let mut pin = Pinned {
        name: "file".into(),
        url: "https://example.invalid/file".into(),
        sha256: "0".repeat(64),
    };
    let fake = Fake { hang: false, asked: 0.into() };
    assert!(matches!(fetch_pinned(&fake, &pin, &to, 100, &|_, _| {}).await, Err(Error::Checksum(n)) if n == "file"));
    assert!(!to.exists());
    pin.sha256 = {
        std::fs::write(tmp.path().join("same"), "not what was pinned").unwrap();
        wms_karaoke::download::sha256_file(&tmp.path().join("same")).unwrap()
    };
    fetch_pinned(&fake, &pin, &to, 100, &|_, _| {}).await.unwrap();
    assert!(to.is_file());
}

async fn finished(k: &wms_karaoke::Karaoke) -> wms_karaoke::Progress {
    loop {
        let p = k.separator_state().await.unwrap().install;
        if !p.running {
            return p;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn an_install_with_a_wrong_download_leaves_nothing() {
    if wms_karaoke::install::supported().is_err() {
        return;
    }
    let fake = Arc::new(Fake { hang: false, asked: 0.into() });
    let d = fake.clone();
    let rig = rig(|_, c| c.downloader = d).await;
    let state = rig.karaoke.separator_state().await.unwrap();
    assert!(state.supported && state.installed.is_none() && state.choices.iter().any(|c| c.accel == Accel::Cpu));
    assert_eq!(rig.karaoke.install(Some(Accel::Cpu)), InstallAnswer::Started);
    let end = finished(&rig.karaoke).await;
    assert!(end.failed.contains("SHA-256"), "{end:?}");
    assert_eq!(fake.asked.load(Ordering::SeqCst), 1, "nothing more is fetched");
    assert!(!rig.path().join("data/separator").exists());
}

#[tokio::test]
async fn a_running_install_can_be_stopped() {
    if wms_karaoke::install::supported().is_err() {
        return;
    }
    let rig = rig(|_, c| c.downloader = Arc::new(Fake { hang: true, asked: 0.into() })).await;
    assert_eq!(rig.karaoke.install(Some(Accel::Cpu)), InstallAnswer::Started);
    let dir = rig.path().join("data/separator");
    while !dir.join("uv").exists() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(rig.karaoke.install(None), InstallAnswer::Running);
    let p = rig.karaoke.separator_state().await.unwrap().install;
    assert!(p.running && p.percent >= 2 && !p.phase.is_empty(), "{p:?}");
    assert!(rig.karaoke.remove_separator().await.unwrap(), "an install was stopped");
    assert!(!dir.exists() && !rig.karaoke.separator_state().await.unwrap().install.running);
    assert!(!rig.karaoke.remove_separator().await.unwrap());
}

#[tokio::test]
async fn small_machines_and_cards_that_are_not_there_are_refused() {
    let cases: [(MachineClass, u64, Option<Accel>, &str); 3] = [
        (MachineClass::Tiny, 16_000, None, "too-small"),
        (MachineClass::Roomy, 2_000, None, "too-small"),
        (MachineClass::Roomy, 16_000, Some(if cfg!(target_os = "macos") { Accel::Cuda } else { Accel::Mps }), "accel"),
    ];
    for (machine, memory, accel, reason) in cases {
        if wms_karaoke::install::supported().is_err() {
            return;
        }
        let rig = rig(|_, c| (c.machine, c.memory_mb) = (machine, memory)).await;
        match rig.karaoke.install(accel) {
            InstallAnswer::Refused(r, why) => assert!(r == reason && !why.is_empty(), "{r}: {why}"),
            other => panic!("{other:?}"),
        }
    }
}
