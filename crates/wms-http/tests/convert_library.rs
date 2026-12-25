// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Converting a library's files through the typed client (RT2-016 to RT2-031, SET-180), with a real FFmpeg on short
//! silent clips made here.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

fn find(name: &str) -> Option<PathBuf> {
    let on_path =
        std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(name)).find(|f| f.is_file()));
    on_path.or_else(|| {
        ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"]
            .iter()
            .map(|d| PathBuf::from(d).join(name))
            .find(|f| f.is_file())
    })
}

/// Two seconds of a test picture with silent sound, in a format the compatible recipe converts.
fn clip(ffmpeg: &Path, to: &Path) {
    let made = std::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i", "testsrc2=size=320x240:rate=25:duration=2"])
        .args(["-f", "lavfi", "-i", "anullsrc=r=44100:cl=stereo", "-t", "2"])
        .args(["-c:v", "mpeg4", "-q:v", "3", "-c:a", "mp3"])
        .arg(to)
        .status()
        .unwrap();
    assert!(made.success());
}

/// A library of these films (number 1) and one of music (number 2), as a scan would have left them.
async fn stock(server: &Server, folder: &Path, films: &[&str]) -> Vec<String> {
    let from = folder.to_string_lossy().into_owned();
    let films: Vec<(String, String)> =
        films.iter().map(|f| ((*f).to_owned(), folder.join(f).to_string_lossy().into_owned())).collect();
    server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (2, 'Songs', 'music', 0)", [])?;
            tx.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [from])?;
            let mut ids = Vec::new();
            for (name, path) in films {
                let title = name.split(" (").next().unwrap().to_owned();
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, added_at, updated_at) VALUES (1, 'movie', ?1, ?2, ?2, 1, 1)",
                    [&path, &title],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 1, 0)",
                    wms_db::rusqlite::params![id, path],
                )?;
                ids.push(id.to_string());
            }
            Ok::<_, wms_library::Error>(ids)
        })
        .await
        .unwrap()
}

fn compatible() -> ConversionPolicy {
    ConversionPolicy {
        preset: Some(ConversionPresetId::Compatible),
        video: Some(ConversionVideo { constant_rate: Some(false), ..Default::default() }),
        ..Default::default()
    }
}

fn rule(output: ConversionOutput) -> ConversionRule {
    ConversionRule { policy: compatible(), output, allow_writes: true, read_only: false, auto: false }
}

fn start(dry: bool, items: &[&String]) -> ConversionStart {
    ConversionStart { dry, items: Some(items.iter().map(|i| (*i).clone()).collect()), policy: None, output: None }
}

/// Starts a run and waits until it has ended.
async fn ran(owner: &Client<Wire>, body: &ConversionStart) -> ConversionRun {
    let started = owner.start_conversion("1", body).await.unwrap();
    let since = Instant::now();
    loop {
        let run = owner.get_conversion_run(&started.run).await.unwrap();
        if !matches!(run.state, ConversionRunState::Queued | ConversionRunState::Running) {
            return run;
        }
        assert!(since.elapsed() < Duration::from_secs(240), "it never ended: {run:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn files(owner: &Client<Wire>, run: &str, state: Option<ConversionFileState>) -> ConversionFiles {
    owner.list_conversion_files(run, &ListConversionFilesQuery { state, limit: None, offset: None }).await.unwrap()
}

async fn leftovers(owner: &Client<Wire>) -> ConversionLeftovers {
    owner.list_conversion_leftovers(&ListConversionLeftoversQuery { library: Some("1".into()) }).await.unwrap()
}

/// Where the library says a title's file is, and the key the next scan knows it by.
async fn place(server: &Server, id: &str) -> (String, String) {
    let id: i64 = id.parse().unwrap();
    server
        .db
        .read(move |c| {
            Ok::<_, wms_db::Error>(
                c.query_row(
                    "SELECT f.path, i.key FROM items i JOIN media_files f ON f.item_id = i.id WHERE i.id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap(),
            )
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn conversion_settings_have_their_defaults_and_limits_and_are_an_administrators() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let now = owner.get_conversion_settings().await.unwrap();
    assert!(!now.enabled && !now.acknowledged && now.low_priority && now.pause_while_streaming && now.use_hardware);
    assert_eq!((now.max_jobs, now.threads, now.min_free_gb, now.settle_seconds), (1, 0, 10, 120));
    assert_eq!((now.hours_on, now.hours_from, now.hours_to), (false, 1, 7));

    // It can't be turned on before the warning was read, and what is left out stays.
    let change = |f: fn(&mut ConversionSettingsChange)| {
        let mut c = ConversionSettingsChange::default();
        f(&mut c);
        c
    };
    assert_eq!(code(owner.set_conversion_settings(&change(|c| c.enabled = Some(true))).await), "invalid");
    let on = change(|c| {
        c.enabled = Some(true);
        c.acknowledged = Some(true);
        c.max_jobs = Some(8);
        c.threads = Some(256);
        c.low_priority = Some(false);
        c.pause_while_streaming = Some(false);
        c.hours_on = Some(true);
        c.hours_from = Some(23);
        c.hours_to = Some(0);
        c.use_hardware = Some(false);
        c.min_free_gb = Some(1);
        c.settle_seconds = Some(10);
    });
    let saved = owner.set_conversion_settings(&on).await.unwrap();
    assert!(saved.enabled && saved.acknowledged && !saved.low_priority && !saved.use_hardware && saved.hours_on);
    assert!(!saved.pause_while_streaming);
    assert_eq!((saved.max_jobs, saved.threads, saved.min_free_gb, saved.settle_seconds), (8, 256, 1, 10));
    let later = owner.set_conversion_settings(&change(|c| c.max_jobs = Some(2))).await.unwrap();
    assert_eq!((later.max_jobs, later.threads, later.hours_from), (2, 256, 23));
    assert_eq!(owner.get_conversion_settings().await.unwrap(), later);
    // The hours can't start and end at the same time, and each number has its limits.
    assert_eq!(code(owner.set_conversion_settings(&change(|c| c.hours_to = Some(23))).await), "invalid");
    let token = server.token("owner").await;
    for body in [
        r#"{"maxJobs":0}"#,
        r#"{"maxJobs":9}"#,
        r#"{"threads":257}"#,
        r#"{"hoursFrom":24}"#,
        r#"{"hoursTo":-1}"#,
        r#"{"minFreeGb":0}"#,
        r#"{"minFreeGb":100001}"#,
        r#"{"settleSeconds":9}"#,
        r#"{"settleSeconds":86401}"#,
    ] {
        let sent = Some(("application/json", body));
        let (status, _, text) = server.raw("PUT", "/api/v2/libtranscode/settings", Some(token.expose()), sent).await;
        assert!(status.is_client_error(), "{body}: {status} {text}");
    }
    assert_eq!(owner.get_conversion_settings().await.unwrap(), later);

    // Nobody else may look at or change any of it.
    let adult =
        NewAccount { name: "adult".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&adult).await.unwrap();
    let adult = server.sign_in("adult").await;
    assert_eq!(code(adult.get_conversion_settings().await), "forbidden");
    assert_eq!(code(adult.set_conversion_settings(&on).await), "forbidden");
    assert_eq!(code(adult.list_conversion_libraries().await), "forbidden");
    assert_eq!(code(adult.start_conversion("1", &start(false, &[])).await), "forbidden");
    assert_eq!(code(adult.undo_conversion("1").await), "forbidden");
    assert_eq!(code(adult.delete_conversion_leftover("1").await), "forbidden");
}

#[tokio::test]
async fn a_librarys_films_are_looked_at_converted_and_put_back() {
    let (Some(ffmpeg), Some(ffprobe)) = (find("ffmpeg"), find("ffprobe")) else { return };
    let tools = wms_media::Tools::locate(wms_media::Locate {
        ffmpeg: Some(ffmpeg.clone()),
        ffprobe: Some(ffprobe),
        ..Default::default()
    })
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("films");
    std::fs::create_dir_all(&folder).unwrap();
    let (lantern, kite) = (folder.join("The Paper Lantern (2011).avi"), folder.join("Kite Weather (2012).avi"));
    clip(&ffmpeg, &lantern);
    clip(&ffmpeg, &kite);
    std::fs::write(folder.join("Old Disc (2001).iso"), b"disc").unwrap();
    let was = std::fs::read(&lantern).unwrap();

    let server = Server::start_describing_with(wms_metadata::FixtureFetch::default(), Some(tools)).await;
    let owner = server.sign_in("owner").await;
    let names = ["The Paper Lantern (2011).avi", "Kite Weather (2012).avi", "Old Disc (2001).iso"];
    let ids = stock(&server, &folder, &names).await;

    // What there is to choose from.
    let options = owner.get_conversion_options().await.unwrap();
    let presets: Vec<&str> = options.presets.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(presets, ["compatible", "save-space", "best-quality"]);
    assert!(options.presets.iter().all(|p| !p.details.is_empty() && !p.cost.is_empty()));
    assert_eq!(options.outputs, [ConversionOutput::Keep, ConversionOutput::Replace, ConversionOutput::Beside]);
    assert!(options.capabilities.h264 && options.capabilities.cores > 0 && options.capabilities.hardware.is_empty());

    // Only libraries of video files, with the reason nothing can be converted yet.
    let libraries = owner.list_conversion_libraries().await.unwrap().libraries;
    assert_eq!(libraries.len(), 1);
    assert_eq!((&*libraries[0].name, libraries[0].items, libraries[0].saved), ("Films", 3, false));
    assert!(libraries[0].blocked.as_deref().unwrap().contains("is off"));
    assert!(owner.set_conversion_rule("2", &rule(ConversionOutput::Keep)).await.is_err(), "songs aren't converted");

    let search = |s: Option<&str>| ListConversionItemsQuery { search: s.map(str::to_owned) };
    assert_eq!(owner.list_conversion_items("1", &search(None)).await.unwrap().items.len(), 3);
    let found = owner.list_conversion_items("1", &search(Some("LANTERN"))).await.unwrap().items;
    assert_eq!((found.len(), &found[0].id, &*found[0].kind), (1, &ids[0], "movie"));

    // One film is looked at and tried without a trace beside it. A recipe names only what differs from its preset.
    let one = ConversionTry { item: ids[0].clone(), policy: Some(compatible()) };
    let preview = owner.preview_conversion("1", &one).await.unwrap();
    let plan = &preview.parts[0].plan;
    assert_eq!(
        (&*preview.title, &*plan.verdict, plan.container.as_deref()),
        ("The Paper Lantern", "convert", Some("mp4"))
    );
    assert!(plan.steps.iter().any(|s| s.kind == "video" && s.action == "convert") && preview.parts[0].seconds > 1.0);
    let tidy = ConversionPolicy { preset: Some(ConversionPresetId::BestQuality), ..Default::default() };
    let tidied = ConversionTry { item: ids[0].clone(), policy: Some(tidy) };
    assert_eq!(owner.preview_conversion("1", &tidied).await.unwrap().parts[0].plan.verdict, "remux");
    let disc = ConversionTry { item: ids[2].clone(), policy: None };
    assert_eq!(owner.preview_conversion("1", &disc).await.unwrap().parts[0].plan.verdict, "refuse");
    assert_eq!(code(owner.sample_conversion("1", &disc).await), "conflict");
    let gone = ConversionTry { item: "999".into(), policy: None };
    assert_eq!(code(owner.preview_conversion("1", &gone).await), "not_found");
    let bad =
        ConversionPolicy { video: Some(ConversionVideo { quality: Some(5), ..Default::default() }), ..compatible() };
    let bad = ConversionTry { item: ids[0].clone(), policy: Some(bad) };
    assert_eq!(code(owner.preview_conversion("1", &bad).await), "invalid");
    let sample = owner.sample_conversion("1", &one).await.unwrap();
    assert!(sample.speed > 0.0 && sample.bytes > 0 && sample.est_file_bytes > 0 && sample.took > 0.0);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 3, "nothing was written beside the films");
    assert_eq!(std::fs::read(&lantern).unwrap(), was);

    // A real run needs a saved recipe and converting turned on.
    assert_eq!(code(owner.start_conversion("1", &start(false, &[])).await), "conflict");
    let saved = owner.set_conversion_rule("1", &rule(ConversionOutput::Keep)).await.unwrap();
    assert!(saved.saved && saved.allow_writes && !saved.read_only && !saved.auto);
    assert_eq!(saved.policy.preset, Some(ConversionPresetId::Custom), "it differs from the preset");
    assert_eq!(saved.policy.audio.as_ref().unwrap().codec, Some(ConversionAudioCodec::Aac), "the rest is the preset's");
    assert_eq!(code(owner.start_conversion("1", &start(false, &[])).await), "conflict");
    let on = ConversionSettingsChange {
        enabled: Some(true),
        acknowledged: Some(true),
        min_free_gb: Some(1),
        ..Default::default()
    };
    owner.set_conversion_settings(&on).await.unwrap();
    assert!(owner.list_conversion_libraries().await.unwrap().libraries[0].blocked.is_none());
    // A read-only library is left alone.
    let mut kept_out = rule(ConversionOutput::Keep);
    kept_out.read_only = true;
    assert!(owner.set_conversion_rule("1", &kept_out).await.unwrap().blocked.unwrap().contains("read-only"));
    // Replacing originals asks for the password first.
    assert_eq!(code(owner.set_conversion_rule("1", &rule(ConversionOutput::Replace)).await), "confirm_needed");
    owner.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
    let replacing = owner.set_conversion_rule("1", &rule(ConversionOutput::Replace)).await.unwrap();
    assert_eq!(replacing.output, ConversionOutput::Replace);
    owner.set_conversion_rule("1", &rule(ConversionOutput::Keep)).await.unwrap();

    // A dry run of the whole library, with a recipe that isn't saved.
    let mut dry = start(true, &[]);
    dry.policy = Some(compatible());
    dry.output = Some(ConversionOutput::Beside);
    let looked = ran(&owner, &dry).await;
    assert_eq!((looked.state, looked.dry, looked.output), (ConversionRunState::Done, true, ConversionOutput::Beside));
    let s = &looked.summary;
    assert_eq!((s.files, s.convert, s.refuse, s.done), (3, 2, 1, 0), "{looked:?}");
    assert!(s.needs_bytes > 0 && s.drives.len() == 1 && s.drives[0].needs == s.needs_bytes, "{s:?}");
    let planned = files(&owner, &looked.id, Some(ConversionFileState::Planned)).await;
    assert_eq!((planned.total, planned.files.len()), (2, 2));
    assert!(planned.files[0].plan.is_some());
    let page = ListConversionFilesQuery { state: None, limit: Some(1), offset: Some(1) };
    let page = owner.list_conversion_files(&looked.id, &page).await.unwrap();
    assert_eq!((page.total, page.files.len()), (3, 1));
    assert!(lantern.exists() && leftovers(&owner).await.files.is_empty());

    // A real one: the new file takes the place, and the library follows it.
    let run = ran(&owner, &start(false, &[&ids[0]])).await;
    assert_eq!((run.state, run.summary.done, run.auto), (ConversionRunState::Done, 1, false), "{run:?}");
    assert!(run.by.is_some() && run.finished_at.is_some() && run.words.contains("Converted 1"));
    let new = folder.join("The Paper Lantern (2011).mp4");
    let here = new.to_string_lossy().into_owned();
    assert!(new.exists() && !lantern.exists());
    assert_eq!(place(&server, &ids[0]).await, (here.clone(), here));
    let left = leftovers(&owner).await;
    assert_eq!((left.files.len(), left.total_bytes), (1, i64::try_from(was.len()).unwrap()));
    let kept = PathBuf::from(left.files[0].kept_path.clone().unwrap());
    assert_eq!(std::fs::read(&kept).unwrap(), was);

    // Put back as it was, once.
    owner.undo_conversion(&left.files[0].id).await.unwrap();
    assert_eq!(std::fs::read(&lantern).unwrap(), was);
    assert!(!new.exists() && !kept.exists() && leftovers(&owner).await.files.is_empty());
    let back = lantern.to_string_lossy().into_owned();
    assert_eq!(place(&server, &ids[0]).await, (back.clone(), back));
    assert_eq!(files(&owner, &run.id, Some(ConversionFileState::Undone)).await.total, 1);
    assert_eq!(code(owner.undo_conversion(&left.files[0].id).await), "conflict");
    assert_eq!(code(owner.delete_conversion_leftover(&left.files[0].id).await), "conflict");

    // Converted again, and the original deleted for good.
    ran(&owner, &start(false, &[&ids[0]])).await;
    let left = leftovers(&owner).await.files;
    owner.delete_conversion_leftover(&left[0].id).await.unwrap();
    assert!(new.exists() && !Path::new(left[0].kept_path.as_ref().unwrap()).exists());
    assert!(leftovers(&owner).await.files.is_empty());
    assert_eq!(code(owner.undo_conversion(&left[0].id).await), "conflict");

    // Written beside: the old file stays in use until the copy is chosen, which can be undone too.
    owner.set_conversion_rule("1", &rule(ConversionOutput::Beside)).await.unwrap();
    ran(&owner, &start(false, &[&ids[1]])).await;
    let left = leftovers(&owner).await.files;
    let copy = PathBuf::from(left[0].made_path.clone().unwrap());
    assert!(copy.exists() && kite.exists() && left[0].kept_path.is_none());
    assert_eq!(place(&server, &ids[1]).await.0, kite.to_string_lossy());
    owner.use_converted_copy(&left[0].id).await.unwrap();
    let new = folder.join("Kite Weather (2012).mp4");
    assert!(new.exists() && !copy.exists() && !kite.exists());
    assert_eq!(place(&server, &ids[1]).await.0, new.to_string_lossy());
    assert_eq!(code(owner.use_converted_copy(&left[0].id).await), "conflict");
    owner.undo_conversion(&left[0].id).await.unwrap();
    assert!(kite.exists() && !new.exists());
    // Or the copy goes.
    ran(&owner, &start(false, &[&ids[1]])).await;
    let left = leftovers(&owner).await.files;
    owner.delete_conversion_leftover(&left[0].id).await.unwrap();
    assert!(kite.exists() && !copy.exists());

    // Every run is on the list, newest first, and in its library's.
    let runs = |library: Option<&str>| ListConversionRunsQuery { library: library.map(str::to_owned) };
    let all = owner.list_conversion_runs(&runs(None)).await.unwrap().runs;
    assert_eq!(all.len(), 5);
    assert_eq!(all.last().unwrap(), &looked);
    assert_eq!(owner.list_conversion_runs(&runs(Some("1"))).await.unwrap().runs.len(), 5);
    assert!(owner.list_conversion_runs(&runs(Some("2"))).await.unwrap().runs.is_empty());
    assert_eq!(code(owner.get_conversion_run("999").await), "not_found");
    assert_eq!(code(owner.start_conversion("1", &start(true, &[&"999".to_owned()])).await), "not_found");
}

/// Saves these recipes one after the other and gives back what was kept of each.
async fn kept(owner: &Client<Wire>, bodies: Vec<serde_json::Value>) -> Vec<serde_json::Value> {
    let mut found = Vec::new();
    for policy in bodies {
        let mut one = rule(ConversionOutput::Keep);
        one.policy = serde_json::from_value(policy).unwrap();
        let saved = owner.set_conversion_rule("1", &one).await.unwrap();
        found.push(serde_json::to_value(&saved.policy).unwrap());
    }
    found
}

#[tokio::test]
async fn every_choice_of_a_recipe_is_kept_and_a_bad_one_is_refused() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let dir = tempfile::tempdir().unwrap();
    stock(&server, dir.path(), &[]).await;
    // Every field said, twice, with other choices.
    let first = serde_json::json!({
        "preset": "custom", "container": "mkv",
        "video": {
            "codec": "hevc", "accept": ["hevc", "av1"], "quality": 23, "speed": "slower", "maxHeight": 1080,
            "hdr": "tonemap", "dolbyVision": "base", "eightBit": true, "deinterlace": true, "constantRate": true,
            "threeD": "flatten", "extraVideo": "drop", "minSavingPercent": 20, "skipBelowKbps": 1500
        },
        "audio": {
            "keep": "languages", "languages": ["en", "ja"], "keepOriginal": true, "untagged": "drop",
            "untaggedAs": "en", "commentary": "drop", "description": "drop", "default": "ja", "codec": "eac3",
            "accept": ["ac3"], "lossless": "convert", "objects": "convert", "maxChannels": 6, "addStereo": true,
            "stereoFirst": true
        },
        "subtitles": {
            "keep": "languages", "languages": ["en"], "forced": "burn-images", "sdh": "drop", "untagged": "drop",
            "images": "export", "text": "srt", "sidecars": "embed"
        }
    });
    let second = serde_json::json!({
        "preset": "custom", "container": "keep",
        "video": {
            "codec": "av1", "accept": [], "quality": 28, "speed": "faster", "maxHeight": 0, "hdr": "refuse",
            "dolbyVision": "keep", "eightBit": false, "deinterlace": false, "constantRate": false,
            "threeD": "refuse", "extraVideo": "keep", "minSavingPercent": 0, "skipBelowKbps": 0
        },
        "audio": {
            "keep": "all", "languages": [], "keepOriginal": false, "untagged": "keep", "untaggedAs": "",
            "commentary": "keep", "description": "keep", "default": "", "codec": "opus", "accept": [],
            "lossless": "keep", "objects": "keep", "maxChannels": 0, "addStereo": false, "stereoFirst": false
        },
        "subtitles": {
            "keep": "none", "languages": [], "forced": "drop", "sdh": "keep", "untagged": "keep", "images": "drop",
            "text": "keep", "sidecars": "leave"
        }
    });
    let saved = kept(&owner, vec![first.clone(), second.clone()]).await;
    assert_eq!(saved, [first, second.clone()]);
    // The words that are left of each choice.
    let word = |group: &str, key: &str, word: &str| {
        let mut one = second.clone();
        one[group][key] = word.into();
        one
    };
    let left = vec![
        word("video", "codec", "keep"),
        word("video", "codec", "h264"),
        word("video", "speed", "balanced"),
        word("video", "hdr", "keep"),
        word("video", "threeD", "keep"),
        word("audio", "codec", "keep"),
        word("audio", "codec", "aac"),
        word("audio", "codec", "ac3"),
        word("subtitles", "keep", "all"),
        word("subtitles", "forced", "keep"),
        word("subtitles", "forced", "burn"),
        word("subtitles", "images", "keep"),
    ];
    assert_eq!(kept(&owner, left.clone()).await, left);
    // A preset is kept by its name and says everything it does.
    for (preset, codec) in [("compatible", "h264"), ("save-space", "hevc"), ("best-quality", "keep")] {
        let saved = kept(&owner, vec![serde_json::json!({ "preset": preset })]).await.remove(0);
        assert_eq!((&saved["preset"], &saved["video"]["codec"]), (&preset.into(), &codec.into()), "{saved}");
    }
    for (group, key, bad) in [
        ("video", "quality", serde_json::json!(37)),
        ("video", "maxHeight", serde_json::json!(9000)),
        ("audio", "maxChannels", serde_json::json!(3)),
        ("audio", "languages", serde_json::json!(["not a language"])),
        ("audio", "keep", serde_json::json!("none")),
    ] {
        let mut one = rule(ConversionOutput::Keep);
        let mut policy = second.clone();
        policy[group][key] = bad;
        one.policy = serde_json::from_value(policy).unwrap();
        assert_eq!(code(owner.set_conversion_rule("1", &one).await), "invalid", "{group}.{key}");
    }
    // Automatic conversion is the library's own switch.
    let mut auto = rule(ConversionOutput::Beside);
    auto.auto = true;
    let saved = owner.set_conversion_rule("1", &auto).await.unwrap();
    assert!(saved.auto && saved.output == ConversionOutput::Beside);
}

/// A longer clip than `clip` makes, so that a run over it can be stopped before it ends.
fn long_clip(ffmpeg: &Path, to: &Path, seconds: u32) {
    let made = std::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i", &format!("testsrc2=size=1280x720:rate=25:duration={seconds}")])
        .args(["-f", "lavfi", "-i", "anullsrc=r=44100:cl=stereo", "-t", &seconds.to_string()])
        .args(["-c:v", "mpeg4", "-q:v", "3", "-c:a", "mp3"])
        .arg(to)
        .status()
        .unwrap();
    assert!(made.success());
}

async fn task_ended(owner: &Client<Wire>, id: &str) -> Task {
    let since = Instant::now();
    loop {
        let task = owner.get_task(id).await.unwrap();
        if task.state != TaskState::Running {
            return task;
        }
        assert!(since.elapsed() < Duration::from_secs(240), "it never ended: {task:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// A run stopped from the list of tasks is started again there, for the films it didn't finish.
#[tokio::test]
async fn a_stopped_conversion_is_started_again_from_its_task() {
    let (Some(ffmpeg), Some(ffprobe)) = (find("ffmpeg"), find("ffprobe")) else { return };
    let find = wms_media::Locate { ffmpeg: Some(ffmpeg.clone()), ffprobe: Some(ffprobe), ..Default::default() };
    let tools = wms_media::Tools::locate(find).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("films");
    std::fs::create_dir_all(&folder).unwrap();
    let names = ["A Short One (2011).avi", "Long Weather (2012).avi"];
    clip(&ffmpeg, &folder.join(names[0]));
    long_clip(&ffmpeg, &folder.join(names[1]), 90);
    let server = Server::start_describing_with(wms_metadata::FixtureFetch::default(), Some(tools)).await;
    let owner = server.sign_in("owner").await;
    stock(&server, &folder, &names).await;
    let on = ConversionSettingsChange {
        enabled: Some(true),
        acknowledged: Some(true),
        min_free_gb: Some(1),
        threads: Some(1),
        ..Default::default()
    };
    owner.set_conversion_settings(&on).await.unwrap();
    owner.set_conversion_rule("1", &rule(ConversionOutput::Keep)).await.unwrap();

    let started = owner.start_conversion("1", &start(false, &[])).await.unwrap();
    assert_eq!(code(owner.retry_task(&started.task).await), "conflict", "it is still running");
    let since = Instant::now();
    while files(&owner, &started.run, Some(ConversionFileState::Done)).await.total == 0 {
        assert!(since.elapsed() < Duration::from_secs(120), "the short one never was done");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    owner.cancel_task(&started.task).await.unwrap();
    let stopped = task_ended(&owner, &started.task).await;
    assert_eq!((stopped.state, stopped.can_retry), (TaskState::Cancelled, true));
    assert_eq!(owner.get_conversion_run(&started.run).await.unwrap().state, ConversionRunState::Cancelled);
    assert!(folder.join(names[1]).exists(), "what was stopped is as it was");

    // Only an administrator starts it again.
    let adult =
        NewAccount { name: "adult".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&adult).await.unwrap();
    assert_eq!(code(server.sign_in("adult").await.retry_task(&started.task).await), "forbidden");

    owner.set_conversion_settings(&ConversionSettingsChange { threads: Some(0), ..Default::default() }).await.unwrap();
    // The recipe it had, though the library's rule says something else by now.
    owner.set_conversion_rule("1", &rule(ConversionOutput::Beside)).await.unwrap();
    let again = owner.retry_task(&started.task).await.unwrap();
    assert_eq!((again.kind.as_str(), again.title.as_str()), ("convert-library", "Converting Films"));
    let done = task_ended(&owner, &again.id).await;
    assert_eq!((done.state, done.can_retry), (TaskState::Done, false), "{done:?}");
    let query = ListConversionRunsQuery { library: Some("1".into()) };
    let run = owner.list_conversion_runs(&query).await.unwrap().runs.remove(0);
    assert_ne!(run.id, started.run);
    assert_eq!((run.summary.files, run.summary.done, run.output), (1, 1, ConversionOutput::Keep), "{run:?}");
    assert!(folder.join("Long Weather (2012).mp4").exists() && !folder.join(names[1]).exists());
    assert_eq!(code(owner.retry_task(&again.id).await), "conflict", "it is done");
    // Every title of the first run is done now, so there is nothing left of it to do.
    assert!(owner.get_task(&started.task).await.unwrap().can_retry);
}

/// A folder with the two parts of a film, of different sizes and frame rates.
fn split_film(ffmpeg: &Path, folder: &Path) -> [PathBuf; 2] {
    let parts = [folder.join("Kite Weather (2012) cd1.avi"), folder.join("Kite Weather (2012) cd2.avi")];
    clip(ffmpeg, &parts[0]);
    let made = std::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i", "testsrc2=size=320x240:rate=15:duration=3"])
        .args(["-f", "lavfi", "-i", "anullsrc=r=44100:cl=stereo", "-t", "3", "-c:v", "mpeg4", "-c:a", "mp3"])
        .arg(&parts[1])
        .status()
        .unwrap();
    assert!(made.success());
    parts
}

/// Gives a title its second file.
async fn second_part(server: &Server, id: &str, part: &Path) {
    let (item, path): (i64, String) = (id.parse().unwrap(), part.to_string_lossy().into_owned());
    let write = server.db.write(move |tx| {
        tx.execute(
            "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 1, ?2, 1, 0)",
            wms_db::rusqlite::params![item, path],
        )?;
        Ok::<_, wms_library::Error>(())
    });
    write.await.unwrap();
}

/// Where the library says the files of a title are, in order.
async fn places(server: &Server, id: &str) -> Vec<PathBuf> {
    let item: i64 = id.parse().unwrap();
    let read = server.db.read(move |c| {
        let mut q = c.prepare("SELECT path FROM media_files WHERE item_id = ?1 ORDER BY part").unwrap();
        let rows = q.query_map([item], |r| r.get::<_, String>(0)).unwrap();
        Ok::<_, wms_db::Error>(rows.map(|p| PathBuf::from(p.unwrap())).collect())
    });
    read.await.unwrap()
}

/// Both files have the same kind of picture.
async fn alike(tools: &wms_media::Tools, files: &[PathBuf; 2]) -> bool {
    let mut pictures = Vec::new();
    for file in files {
        let info = tools.probe(file).await.unwrap();
        let v = info.video().and_then(|s| s.video.clone()).unwrap();
        let rate = v.frame_rate.map(|(n, d)| (f64::from(n) / f64::from(d)).round() as u32);
        pictures.push((v.width, v.height, v.pixel_format, v.sample_aspect, rate));
    }
    pictures[0] == pictures[1]
}

fn converting_on() -> ConversionSettingsChange {
    ConversionSettingsChange {
        enabled: Some(true),
        acknowledged: Some(true),
        min_free_gb: Some(1),
        ..Default::default()
    }
}

/// The two parts of a film, of different sizes, get one picture and stay the film's two files (one film, no more). What
/// is done to one of them after that is done to both, or to neither.
#[tokio::test]
async fn the_parts_of_a_split_film_are_converted_to_one_picture_and_put_back_together() {
    let (Some(ffmpeg), Some(ffprobe)) = (find("ffmpeg"), find("ffprobe")) else { return };
    let at = wms_media::Locate { ffmpeg: Some(ffmpeg.clone()), ffprobe: Some(ffprobe), ..Default::default() };
    let tools = wms_media::Tools::locate(at).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("films");
    std::fs::create_dir_all(&folder).unwrap();
    let parts = split_film(&ffmpeg, &folder);
    let bytes = || parts.clone().map(|p| std::fs::read(p).ok());
    let was = bytes();
    let new = parts.clone().map(|p| p.with_extension("mp4"));
    let server = Server::start_describing_with(wms_metadata::FixtureFetch::default(), Some(tools.clone())).await;
    let owner = server.sign_in("owner").await;
    let id = stock(&server, &folder, &["Kite Weather (2012) cd1.avi"]).await.remove(0);
    second_part(&server, &id, &parts[1]).await;
    owner.set_conversion_settings(&converting_on()).await.unwrap();
    owner.set_conversion_rule("1", &rule(ConversionOutput::Keep)).await.unwrap();

    let look = owner.preview_conversion("1", &ConversionTry { item: id.clone(), policy: None }).await.unwrap();
    assert_eq!(look.parts.len(), 2);
    assert!(look.parts.iter().all(|p| p.plan.notes.iter().any(|n| n.contains("split movie"))), "{look:?}");
    let run = ran(&owner, &start(false, &[&id])).await;
    assert_eq!((run.state, run.summary.done), (ConversionRunState::Done, 2), "{run:?}");
    assert!(alike(&tools, &new).await);
    assert_eq!(places(&server, &id).await, new);

    // The original of one part isn't there: neither is put back, and it can still be done once it is.
    let left = leftovers(&owner).await.files;
    assert_eq!(left.len(), 2);
    let kept = PathBuf::from(left.iter().find(|f| f.part == 1).unwrap().kept_path.clone().unwrap());
    let first = left.iter().find(|f| f.part == 0).unwrap().id.clone();
    std::fs::rename(&kept, dir.path().join("elsewhere")).unwrap();
    assert_eq!(code(owner.undo_conversion(&first).await), "conflict");
    assert!(new.iter().all(|p| p.exists()) && !parts.iter().any(|p| p.exists()));
    assert_eq!(places(&server, &id).await, new);
    std::fs::rename(dir.path().join("elsewhere"), &kept).unwrap();

    // Undoing one part undoes both, and the answer says so.
    let undone = owner.undo_conversion(&first).await.unwrap().files;
    let told: Vec<_> = undone.iter().map(|f| (f.part, f.state, f.made_path.is_none(), f.kept_path.is_none())).collect();
    assert_eq!(told, [0, 1].map(|n| (n, ConversionFileState::Undone, true, true)));
    assert_eq!(bytes(), was);
    assert!(!new.iter().any(|p| p.exists()) && leftovers(&owner).await.files.is_empty());
    assert_eq!(places(&server, &id).await, parts);

    // The copies written beside both are used together, and with one missing neither is.
    owner.set_conversion_rule("1", &rule(ConversionOutput::Beside)).await.unwrap();
    ran(&owner, &start(false, &[&id])).await;
    let left = leftovers(&owner).await.files;
    let copies: Vec<PathBuf> = left.iter().map(|f| PathBuf::from(f.made_path.clone().unwrap())).collect();
    assert_eq!(copies.len(), 2);
    std::fs::rename(&copies[1], dir.path().join("elsewhere")).unwrap();
    assert_eq!(code(owner.use_converted_copy(&left[0].id).await), "conflict");
    assert_eq!(bytes(), was);
    std::fs::rename(dir.path().join("elsewhere"), &copies[1]).unwrap();
    let used = owner.use_converted_copy(&left[1].id).await.unwrap().files;
    assert_eq!((used.len(), used.iter().all(|f| f.kept_path.is_some())), (2, true));
    assert_eq!(places(&server, &id).await, new);
    // Both originals are deleted together, unless a new file is missing.
    std::fs::rename(&new[1], dir.path().join("elsewhere")).unwrap();
    assert_eq!(code(owner.delete_conversion_leftover(&left[0].id).await), "conflict");
    assert_eq!(leftovers(&owner).await.files.len(), 2);
    std::fs::rename(dir.path().join("elsewhere"), &new[1]).unwrap();
    assert_eq!(owner.delete_conversion_leftover(&left[0].id).await.unwrap().files.len(), 2);
    assert!(leftovers(&owner).await.files.is_empty() && new.iter().all(|p| p.exists()));
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2, "nothing is left beside the film");
}

/// The server stopped between the swaps of a film's two parts, and after the only one of another: the next run finds the
/// first film as it was and matches its parts again, and the other as done.
#[tokio::test]
async fn a_split_film_that_a_crash_left_half_swapped_is_put_right_by_the_next_run() {
    use wms_play::convert as conv;

    let (Some(ffmpeg), Some(ffprobe)) = (find("ffmpeg"), find("ffprobe")) else { return };
    let at = wms_media::Locate { ffmpeg: Some(ffmpeg.clone()), ffprobe: Some(ffprobe), ..Default::default() };
    let tools = wms_media::Tools::locate(at).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("films");
    std::fs::create_dir_all(&folder).unwrap();
    let parts = split_film(&ffmpeg, &folder);
    let boat = folder.join("Tin Boat (2013).avi");
    clip(&ffmpeg, &boat);
    let was = parts.clone().map(|p| std::fs::read(p).unwrap());
    let server = Server::start_describing_with(wms_metadata::FixtureFetch::default(), Some(tools.clone())).await;
    let owner = server.sign_in("owner").await;
    let ids = stock(&server, &folder, &["Kite Weather (2012) cd1.avi", "Tin Boat (2013).avi"]).await;
    second_part(&server, &ids[0], &parts[1]).await;

    // On the disk: the first part and the other film swapped, with their originals kept, and the new file of the second
    // part still in the work folder.
    let now = i64::try_from(std::time::UNIX_EPOCH.elapsed().unwrap().as_secs()).unwrap();
    let originals = folder.join(conv::ORIGINALS_FOLDER);
    let work = folder.join(conv::WORK_FOLDER);
    std::fs::create_dir_all(&originals).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    for old in [&parts[0], &boat] {
        let (new, name) = (old.with_extension("mp4"), old.file_name().unwrap().to_string_lossy().into_owned());
        let made = std::process::Command::new(&ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
            .arg(old)
            .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac"])
            .arg(&new)
            .status()
            .unwrap();
        assert!(made.success());
        let size_before = i64::try_from(std::fs::metadata(old).unwrap().len()).unwrap();
        let record =
            conv::swap::Record { made: new, moved: originals.join(&name), was: old.clone(), size_before, at: now };
        std::fs::rename(old, &record.moved).unwrap();
        let beside = originals.join(format!("{name}.wittymedia.json"));
        std::fs::write(beside, serde_json::to_vec(&record).unwrap()).unwrap();
    }
    std::fs::write(work.join("0123456789abcdef.mp4"), b"the second part's new file").unwrap();
    // In the database: the run and its files as they are while it goes.
    let cut_short = conv::RunRecord {
        id: 1,
        library_id: 1,
        dry: false,
        auto: false,
        policy: conv::preset_policy(conv::PresetId::Compatible).unwrap(),
        output: conv::policy::Output::Keep,
        state: conv::RunState::Running,
        by: "Someone".into(),
        created_at: now - 60,
        finished_at: None,
        summary: conv::Summary { files: 3, ..conv::Summary::default() },
    };
    let record = serde_json::to_string(&cut_short).unwrap();
    let rows: Vec<(i64, i64, String)> = [(&ids[0], 0, &parts[0]), (&ids[0], 1, &parts[1]), (&ids[1], 0, &boat)]
        .into_iter()
        .map(|(id, part, path)| (id.parse().unwrap(), part, serde_json::json!({ "path": path }).to_string()))
        .collect();
    let write = server.db.write(move |tx| {
        tx.execute(
            "INSERT INTO convert_runs (id, library_id, kind, finished, at, record) VALUES (1, 1, 'transcode', 0, 1, ?1)",
            [record],
        )?;
        for (item, part, facts) in rows {
            tx.execute(
                "INSERT INTO convert_files (run_id, item_id, part, state, facts) VALUES (1, ?1, ?2, 'running', ?3)",
                wms_db::rusqlite::params![item, part, facts],
            )?;
        }
        Ok::<_, wms_library::Error>(())
    });
    write.await.unwrap();

    owner.set_conversion_settings(&converting_on()).await.unwrap();
    owner.set_conversion_rule("1", &rule(ConversionOutput::Keep)).await.unwrap();
    let run = ran(&owner, &start(false, &[&ids[0]])).await;
    assert_eq!((run.state, run.summary.done), (ConversionRunState::Done, 2), "{run:?}");
    let new = parts.clone().map(|p| p.with_extension("mp4"));
    assert!(alike(&tools, &new).await, "the parts are matched again");
    assert_eq!(places(&server, &ids[0]).await, new);
    assert!(!work.exists());
    let left = leftovers(&owner).await.files;
    assert_eq!(left.len(), 3);
    for (n, part) in parts.iter().enumerate() {
        let path = part.to_string_lossy();
        let kept = left.iter().find(|f| f.path == path).unwrap().kept_path.clone().unwrap();
        assert_eq!(std::fs::read(kept).unwrap(), was[n], "the original, not what the crash left");
    }

    // The run that was cut short says so. The film it had finished is done, and can be undone.
    assert_eq!(owner.get_conversion_run("1").await.unwrap().state, ConversionRunState::Interrupted);
    let done = files(&owner, "1", Some(ConversionFileState::Done)).await.files;
    assert_eq!((done.len(), &done[0].item), (1, &ids[1]));
    assert_eq!(places(&server, &ids[1]).await, [boat.with_extension("mp4")]);
    owner.undo_conversion(&done[0].id).await.unwrap();
    assert!(boat.exists() && !boat.with_extension("mp4").exists());
    assert_eq!(places(&server, &ids[1]).await, [boat]);
}

/// Pausing a conversion's task holds it where it is, with every file as it was; it goes on from there, with the next film
/// after it.
#[tokio::test]
async fn a_conversion_of_a_library_is_paused_and_goes_on() {
    let (Some(ffmpeg), Some(ffprobe)) = (find("ffmpeg"), find("ffprobe")) else { return };
    let at = wms_media::Locate { ffmpeg: Some(ffmpeg.clone()), ffprobe: Some(ffprobe), ..Default::default() };
    let tools = wms_media::Tools::locate(at).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("films");
    std::fs::create_dir_all(&folder).unwrap();
    let names = ["Long Weather (2012).avi", "Short Weather (2013).avi"];
    long_clip(&ffmpeg, &folder.join(names[0]), 30);
    clip(&ffmpeg, &folder.join(names[1]));
    let was = std::fs::read(folder.join(names[0])).unwrap();
    let server = Server::start_describing_with(wms_metadata::FixtureFetch::default(), Some(tools)).await;
    let owner = server.sign_in("owner").await;
    stock(&server, &folder, &names).await;
    owner.set_conversion_settings(&ConversionSettingsChange { threads: Some(1), ..converting_on() }).await.unwrap();
    owner.set_conversion_rule("1", &rule(ConversionOutput::Keep)).await.unwrap();

    let started = owner.start_conversion("1", &start(false, &[])).await.unwrap();
    let id = started.task;
    let since = Instant::now();
    while !owner.get_task(&id).await.unwrap().detail.is_some_and(|d| d.starts_with("Converting Long Weather")) {
        assert!(since.elapsed() < Duration::from_secs(120), "it never began");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let paused = owner.pause_task(&id).await.unwrap();
    assert_eq!((paused.state, paused.can_pause), (TaskState::Paused, true));
    assert_eq!(code(owner.pause_task(&id).await), "conflict", "it is paused already");
    // What it writes stands still, in the work folder, and the film is as it was.
    let written = || {
        let work = std::fs::read_dir(folder.join(wms_play::convert::WORK_FOLDER)).unwrap();
        work.map(|f| f.unwrap().metadata().unwrap().len()).sum::<u64>()
    };
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let before = written();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(written(), before);
    let held = owner.get_task(&id).await.unwrap();
    assert_eq!((held.state, held.detail.as_deref(), held.done), (TaskState::Paused, Some("Paused"), Some(0)));
    assert_eq!(owner.get_conversion_run(&started.run).await.unwrap().state, ConversionRunState::Running);
    assert_eq!(std::fs::read(folder.join(names[0])).unwrap(), was);
    assert!(names.iter().all(|n| !folder.join(n).with_extension("mp4").exists()));

    assert_eq!(owner.resume_task(&id).await.unwrap().state, TaskState::Running);
    assert_eq!(code(owner.resume_task(&id).await), "conflict", "it isn't paused");
    let done = task_ended(&owner, &id).await;
    assert_eq!((done.state, done.done, done.total), (TaskState::Done, Some(2), Some(2)), "{done:?}");
    assert!(names.iter().all(|n| folder.join(n).with_extension("mp4").exists()));

    // One that is paused can be stopped, and leaves the film alone.
    let long = folder.join("Longer Weather (2014).avi");
    long_clip(&ffmpeg, &long, 30);
    let (path, was) = (long.to_string_lossy().into_owned(), std::fs::read(&long).unwrap());
    let write = server.db.write(move |tx| {
        tx.execute(
            "INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at) VALUES (90, 1, 'movie', ?1, 'Longer', 'longer', 1, 1)",
            [&path],
        )?;
        tx.execute("INSERT INTO media_files (item_id, part, path, size, modified) VALUES (90, 0, ?1, 1, 0)", [&path])?;
        Ok::<_, wms_library::Error>(())
    });
    write.await.unwrap();
    let id = owner.start_conversion("1", &start(false, &[&"90".to_owned()])).await.unwrap().task;
    owner.pause_task(&id).await.unwrap();
    owner.cancel_task(&id).await.unwrap();
    let since = Instant::now();
    while matches!(owner.get_task(&id).await.unwrap().state, TaskState::Paused | TaskState::Running) {
        assert!(since.elapsed() < Duration::from_secs(60), "it never stopped");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(owner.get_task(&id).await.unwrap().state, TaskState::Cancelled);
    assert_eq!(std::fs::read(&long).unwrap(), was);
    assert!(!folder.join(wms_play::convert::WORK_FOLDER).exists());
}
