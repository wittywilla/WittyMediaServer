// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Files sent as answers: whole, or the one range a player or a resumed download asks for, read in pieces that reuse
//! their buffers and, when there's a limit, read only when they're due (`wms_remote::throttle::FileBody`).

use std::{
    io::{self, Seek, SeekFrom},
    path::PathBuf,
};

use axum::{
    body::Body,
    response::{IntoResponse, Response},
};
use http::{HeaderValue, StatusCode, header};
use wms_api::Problem;
use wms_remote::throttle::FileBody;

/// The file at `path` as an answer, in the range `range` asks for (`bytes=a-b`, `bytes=a-` or `bytes=-n`), at no
/// more than `bits_per_sec` (zero is no limit). The answer says its length and that ranges may be asked for; the
/// caller adds what the file is. A range outside the file is answered 416 with the file's length. Fails only when
/// the file can't be opened.
pub(crate) async fn send(path: PathBuf, range: Option<&str>, bits_per_sec: u64) -> io::Result<Response> {
    let range = range.map(str::to_owned);
    let opened = tokio::task::spawn_blocking(move || -> io::Result<_> {
        let mut file = std::fs::File::open(&path)?;
        let length = file.metadata()?.len();
        let part = match range.as_deref().map(|r| parse_range(r, length)) {
            None => Part::Whole,
            Some(Some((start, end))) => {
                file.seek(SeekFrom::Start(start))?;
                Part::Range(start, end)
            }
            Some(None) => Part::Outside,
        };
        Ok((file, length, part))
    })
    .await
    .map_err(io::Error::other)??;
    let (file, length, part) = opened;
    let (status, count) = match part {
        Part::Outside => {
            let mut answer =
                Problem::new(StatusCode::RANGE_NOT_SATISFIABLE, "bad_range", "That part of the file isn't there")
                    .into_response();
            if let Ok(v) = HeaderValue::from_str(&format!("bytes */{length}")) {
                answer.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            return Ok(answer);
        }
        Part::Whole => (StatusCode::OK, length),
        Part::Range(start, end) => (StatusCode::PARTIAL_CONTENT, end - start + 1),
    };
    let mut answer = (status, Body::new(FileBody::new(file, count, bits_per_sec))).into_response();
    let headers = answer.headers_mut();
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(count));
    if let Part::Range(start, end) = part
        && let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{length}"))
    {
        headers.insert(header::CONTENT_RANGE, v);
    }
    Ok(answer)
}

/// Which part of a file is sent.
#[derive(Debug, Clone, Copy)]
enum Part {
    Whole,
    /// From and to, both counted in.
    Range(u64, u64),
    /// A range that isn't in the file.
    Outside,
}

/// One range of `bytes=a-b`, `bytes=a-` or `bytes=-n`, inside a file of `length`. More than one isn't offered.
fn parse_range(text: &str, length: u64) -> Option<(u64, u64)> {
    let spec = text.trim().strip_prefix("bytes=")?;
    if spec.contains(',') || length == 0 {
        return None;
    }
    let (from, to) = spec.split_once('-')?;
    let (start, end) = match (from.trim(), to.trim()) {
        ("", n) => (length.saturating_sub(n.parse::<u64>().ok().filter(|n| *n > 0)?), length - 1),
        (a, "") => (a.parse().ok()?, length - 1),
        (a, b) => (a.parse().ok()?, b.parse::<u64>().ok()?.min(length - 1)),
    };
    (start <= end && start < length).then_some((start, end))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use http_body_util::BodyExt;

    use super::*;

    #[test]
    fn ranges_are_read_as_the_standard_says() {
        assert_eq!(parse_range("bytes=0-9", 100), Some((0, 9)));
        assert_eq!(parse_range("bytes=90-", 100), Some((90, 99)));
        assert_eq!(parse_range("bytes=-4", 100), Some((96, 99)));
        assert_eq!(parse_range("bytes=-400", 100), Some((0, 99)));
        assert_eq!(parse_range("bytes=50-1000", 100), Some((50, 99)));
        for bad in ["bytes=100-", "bytes=9-0", "bytes=0-1,5-6", "bytes=-0", "lines=0-9", "bytes=x-"] {
            assert_eq!(parse_range(bad, 100), None, "{bad}");
        }
        assert_eq!(parse_range("bytes=0-0", 0), None);
    }

    #[tokio::test]
    async fn a_file_is_sent_whole_or_in_part() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("f.bin");
        let bytes: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&path, &bytes).unwrap();

        let whole = send(path.clone(), None, 0).await.unwrap();
        assert_eq!(whole.status(), StatusCode::OK);
        assert_eq!(whole.headers()[header::CONTENT_LENGTH], "200000");
        assert_eq!(whole.headers()[header::ACCEPT_RANGES], "bytes");
        assert!(whole.into_body().collect().await.unwrap().to_bytes() == bytes);

        let part = send(path.clone(), Some("bytes=70000-150000"), 0).await.unwrap();
        assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(part.headers()[header::CONTENT_RANGE], "bytes 70000-150000/200000");
        assert!(part.into_body().collect().await.unwrap().to_bytes() == bytes[70_000..=150_000]);

        let outside = send(path.clone(), Some("bytes=300000-"), 0).await.unwrap();
        assert_eq!(outside.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(outside.headers()[header::CONTENT_RANGE], "bytes */200000");

        assert!(send(folder.path().join("missing"), None, 0).await.is_err());
    }
}
