// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! MIDI songs through the server: scanned for their title and length, and streamed as sound. Nothing is played.

#![allow(clippy::unwrap_used)]

mod support;

use std::time::Duration;

use bytes::Bytes;
use http::StatusCode;
use support::Server;
use witty_client_api::types::*;

/// A MIDI file of two one-second notes at 120 beats a minute, with or without a track name.
fn midi(name: &str) -> Vec<u8> {
    let mut track = Vec::new();
    if !name.is_empty() {
        track.extend([0x00, 0xff, 0x03, name.len() as u8]);
        track.extend(name.bytes());
    }
    for key in [60, 67] {
        // 192 ticks, two beats of 96, is one second.
        track.extend([0x00, 0x90, key, 100, 0x81, 0x40, 0x80, key, 0]);
    }
    track.extend([0x00, 0xff, 0x2f, 0x00]);
    let mut out = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk".to_vec();
    out.extend((track.len() as u32).to_be_bytes());
    out.extend(track);
    out
}

/// The same file wrapped in RIFF, as `.rmi` files are.
fn wrapped(midi: &[u8]) -> Vec<u8> {
    let mut out = b"RIFF".to_vec();
    out.extend((midi.len() as u32 + 12).to_le_bytes());
    out.extend(b"RMIDdata");
    out.extend((midi.len() as u32).to_le_bytes());
    out.extend(midi);
    out
}

#[tokio::test]
async fn midi_songs_are_scanned_and_streamed_as_sound() {
    let server = Server::start_scanning().await;
    server.app.enable_midi(server.data.join("midi-cache"));
    let music = tempfile::tempdir().unwrap();
    let album = music.path().join("Paper Band").join("Harbour");
    std::fs::create_dir_all(&album).unwrap();
    std::fs::write(album.join("01 first.mid"), midi("Tin Whistle")).unwrap();
    std::fs::write(album.join("02 Reef.kar"), midi("")).unwrap();
    std::fs::write(album.join("03 third.rmi"), wrapped(&midi("Wrapped Tune"))).unwrap();
    std::fs::write(album.join("04 Broken.midi"), b"MThd but nothing a player could use").unwrap();

    let token = server.token("owner").await.expose().to_owned();
    let owner = server.sign_in("owner").await;
    let folders = vec![music.path().to_str().unwrap().to_owned()];
    let library =
        owner.create_library(&LibraryInput { name: "Music".into(), kind: LibraryKind::Music, folders }).await.unwrap();
    let mut tracks = Vec::new();
    for _ in 0..600 {
        let done = !owner.get_scan(&library.id).await.unwrap().scanning;
        tracks = server
            .db
            .read(|c| {
                let mut q = c.prepare("SELECT id, title, runtime_ms FROM items WHERE kind = 'track' ORDER BY id")?;
                let rows =
                    q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))?;
                Ok::<_, wms_db::Error>(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap();
        if done && tracks.len() >= 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tracks.sort_by(|a, b| a.1.cmp(&b.1));
    let titles: Vec<&str> = tracks.iter().map(|t| t.1.as_str()).collect();
    assert!(titles[0].ends_with("Reef"), "{titles:?}");
    assert_eq!(titles[1..], ["Tin Whistle", "Wrapped Tune"], "the damaged file is left out");
    assert!(tracks.iter().all(|t| t.2 == 2000), "{tracks:?}");

    let audio = |id: i64, range: Option<&'static str>| {
        let (server, token) = (&server, &token);
        async move {
            let headers: Vec<(&str, &str)> = range.map(|r| ("range", r)).into_iter().collect();
            let path = format!("/api/v2/items/{id}/stream");
            server.bytes("GET", &path, Some(token), &headers, Bytes::new()).await
        }
    };
    let (status, headers, wav) = audio(tracks[1].0, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "audio/wav");
    assert_eq!((&wav[..4], &wav[8..12]), (&b"RIFF"[..], &b"WAVE"[..]));
    // 16-bit stereo at 44.1 kHz: the two seconds of notes, and a little for the last one to die away.
    let frames = (wav.len() - 44) / 4;
    assert!((88_200..6 * 44_100).contains(&frames), "{frames}");
    assert!(wav[44..].chunks(2).any(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs() > 500), "silent");

    let (status, _, piece) = audio(tracks[1].0, Some("bytes=44-143")).await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(piece, wav[44..144]);

    // Kept on a device: the sound, not the notes, and in no other size.
    let api = |method: &'static str, path: String, body: &'static str| {
        let (server, token) = (&server, &token);
        async move {
            let headers = [("content-type", "application/json")];
            let path = format!("/api/v2{path}");
            let (status, headers, answer) =
                server.bytes(method, &path, Some(token), &headers, Bytes::from_static(body.as_bytes())).await;
            let json = serde_json::from_slice::<serde_json::Value>(&answer).unwrap_or_default();
            (status, headers, json, answer)
        }
    };
    let id = tracks[1].0;
    let (status, _, sizes, _) = api("GET", format!("/offline/items/{id}"), "").await;
    assert_eq!(status, StatusCode::OK, "{sizes}");
    assert_eq!(sizes["sizes"].as_array().unwrap().len(), 1, "{sizes}");
    let (status, _, kept, _) = api("POST", format!("/offline/items/{id}"), r#"{"quality":"original"}"#).await;
    assert!(status.is_success(), "{status} {kept}");
    assert_eq!((kept["state"].as_str(), kept["bytes"].as_u64()), (Some("ready"), Some(wav.len() as u64)));
    let (status, headers, _, copy) = api("GET", format!("/offline/items/{id}/copies/original"), "").await;
    assert_eq!((status, headers["content-type"].to_str().unwrap()), (StatusCode::OK, "audio/wav"));
    assert_eq!(copy, wav);

    // Damaged since the scan: a clear answer.
    std::fs::write(album.join("03 third.rmi"), b"no longer a song").unwrap();
    let (status, _, problem) = audio(tracks[2].0, None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(String::from_utf8_lossy(&problem).contains("isn't a MIDI file"), "{problem:?}");
}
