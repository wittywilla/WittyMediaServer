// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! SID and AdLib tunes through the server: scanned for title, author, length and songs, and streamed as sound.
//! The tunes are made here. Nothing is played.

#![allow(clippy::unwrap_used)]

mod support;

use std::time::Duration;

use bytes::Bytes;
use http::StatusCode;
use support::Server;
use witty_client_api::types::*;

/// A PSID of two songs with `code` at $1000, called at `play` once a picture.
fn sid(play: u16, code: &[u8]) -> Vec<u8> {
    let mut out = b"PSID".to_vec();
    for word in [2u16, 0x7c, 0x1000, 0x1000, play, 2, 1] {
        out.extend(word.to_be_bytes());
    }
    out.extend([0; 4]);
    for text in ["Two Beeps", "A Tester", "1987 Nobody"] {
        let mut field = [0; 32];
        field[..text.len()].copy_from_slice(text.as_bytes());
        out.extend(field);
    }
    out.extend([0, 0x14, 0, 0, 0, 0]);
    out.extend(code);
    out
}

/// Each song sounds until the play routine has counted down, then stops.
fn two_beeps() -> Vec<u8> {
    let mut code = vec![0xc9, 0x00, 0xd0, 0x04, 0xa9, 50, 0xd0, 0x02, 0xa9, 100, 0x85, 0xfb];
    for (value, register) in [(0x0f, 0x18), (0x00, 0x05), (0xf0, 0x06), (0x25, 0x01), (0x11, 0x04)] {
        code.extend([0xa9, value, 0x8d, register, 0xd4]);
    }
    code.push(0x60);
    let play = 0x1000 + code.len() as u16;
    code.extend([0xc6, 0xfb, 0xd0, 0x05, 0xa9, 0x10, 0x8d, 0x04, 0xd4, 0x60]);
    sid(play, &code)
}

/// An IMF file: one note held for a second.
fn imf() -> Vec<u8> {
    let mut out = vec![0, 0, 0, 0];
    for (register, value, wait) in
        [(0x20u8, 0x01u8, 0u16), (0x23, 0x01, 0), (0x60, 0xf0, 0), (0x63, 0xf0, 0), (0xa0, 0x44, 0), (0xb0, 0x32, 560)]
    {
        out.extend([register, value]);
        out.extend(wait.to_le_bytes());
    }
    out
}

#[tokio::test]
async fn tunes_are_scanned_and_streamed_as_sound() {
    let server = Server::start_scanning().await;
    server.app.enable_midi(server.data.join("midi-cache"));
    let music = tempfile::tempdir().unwrap();
    let album = music.path().join("Paper Band").join("Harbour");
    std::fs::create_dir_all(&album).unwrap();
    std::fs::write(album.join("01 beeps.sid"), two_beeps()).unwrap();
    std::fs::write(album.join("02 Reef.imf"), imf()).unwrap();
    // Calls a routine of the computer's ROM.
    std::fs::write(album.join("03 rom.sid"), sid(0x1000, &[0x20, 0xd2, 0xff, 0x60])).unwrap();
    std::fs::write(album.join("04 broken.dro"), b"DBRAWOPL and nothing more").unwrap();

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
        if done && tracks.len() >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tracks.sort_by(|a, b| a.1.cmp(&b.1));
    let titles: Vec<&str> = tracks.iter().map(|t| t.1.as_str()).collect();
    assert_eq!(titles.len(), 2, "what needs the ROMs and what is damaged are left out: {titles:?}");
    assert!(titles[0].ends_with("Reef"), "{titles:?}");
    assert_eq!(titles[1], "Two Beeps");
    // Four seconds for the first song and five for the second.
    assert!((8_800..9_200).contains(&tracks[1].2), "{tracks:?}");

    let said = owner.get_title_tracks(&tracks[1].0.to_string()).await.unwrap();
    let songs: Vec<_> = said.chapters.iter().map(|c| c.title.clone().unwrap_or_default()).collect();
    assert_eq!(songs, ["1", "2"]);

    for (id, channels) in [(tracks[1].0, 1), (tracks[0].0, 2)] {
        let path = format!("/api/v2/items/{id}/stream");
        let (status, headers, wav) = server.bytes("GET", &path, Some(&token), &[], Bytes::new()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers["content-type"], "audio/wav");
        assert_eq!((&wav[..4], &wav[8..12], wav[22]), (&b"RIFF"[..], &b"WAVE"[..], channels));
        assert!(wav[44..].chunks(2).any(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs() > 500), "silent");
    }
}
