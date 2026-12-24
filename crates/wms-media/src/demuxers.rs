// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which endings the server's FFmpeg reads: its readers (demuxers) and the endings each names. Asking takes one start
//! of FFmpeg for every reader, so the caller keeps the answer for as long as the build is the same ([`Tools::build`]).

use std::collections::BTreeSet;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::formats::LIBRARY_FORMATS;
use crate::proc::{self, RunOptions};
use crate::tools::Tools;

/// How many readers are asked about at once.
const AT_ONCE: usize = 8;

/// Each reader's name, as `-demuxers` lists it, and the endings it names.
pub type Readers = Vec<(String, Vec<String>)>;

/// The names in `ffmpeg -demuxers`: lines of the flag D and a name, which may be several with commas.
pub fn parse_demuxer_names(listing: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let mut body = false;
    for line in listing.lines() {
        let mut f = line.split_whitespace();
        let first = f.next().unwrap_or_default();
        if !first.is_empty() && first.bytes().all(|b| b == b'-') {
            body = true;
        } else if body
            && first.starts_with('D')
            && let Some(name) = f.next()
        {
            // FFmpeg 7.1 and later put a `d` between the two for a device.
            let name = if name == "d" { continue } else { name };
            set.insert(name.to_owned());
        }
    }
    set
}

/// The endings in `ffmpeg -h demuxer=NAME`.
pub fn parse_common_extensions(help: &str) -> Vec<String> {
    let Some(line) = help.lines().find_map(|l| l.trim().strip_prefix("Common extensions:")) else { return Vec::new() };
    line.trim().trim_end_matches('.').split(',').map(str::trim).filter(|e| !e.is_empty()).map(str::to_owned).collect()
}

impl Tools {
    async fn listed_readers(&self) -> Option<BTreeSet<String>> {
        let opts = RunOptions { timeout: Some(Duration::from_secs(30)), ..RunOptions::default() };
        let out = proc::run_checked(&self.ffmpeg, &proc::args(["-hide_banner", "-demuxers"]), &opts).await.ok()?;
        let names = parse_demuxer_names(&String::from_utf8_lossy(&out.stdout));
        (!names.is_empty()).then_some(names)
    }

    /// What tells one FFmpeg build from another: its version and the readers it has. `None` when it can't be asked.
    pub async fn build(&self) -> Option<String> {
        let version = self.version.as_deref()?;
        let names = self.listed_readers().await?.into_iter().collect::<Vec<_>>().join(" ");
        let digest = Sha256::digest(names.as_bytes());
        let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
        Some(format!("{version} {hex}"))
    }

    /// Asks FFmpeg for the endings of each reader a library file may be read with ([`LIBRARY_FORMATS`]).
    pub async fn reader_endings(&self) -> Option<Readers> {
        let allowed: BTreeSet<&str> = LIBRARY_FORMATS.split(',').collect();
        let names = self.listed_readers().await?;
        let mut wanted = names.into_iter().filter(|n| n.split(',').any(|p| allowed.contains(p)));
        let mut jobs = tokio::task::JoinSet::new();
        let mut all = Readers::new();
        loop {
            while jobs.len() < AT_ONCE {
                let Some(name) = wanted.next() else { break };
                let ffmpeg = self.ffmpeg.clone();
                jobs.spawn(async move {
                    let first = name.split(',').next().unwrap_or_default();
                    let args = proc::args(["-hide_banner", "-h", &format!("demuxer={first}")]);
                    let opts = RunOptions { timeout: Some(Duration::from_secs(15)), ..RunOptions::default() };
                    let out = proc::run(&ffmpeg, &args, &opts).await.ok()?;
                    let endings = parse_common_extensions(&String::from_utf8_lossy(&out.stdout));
                    (!endings.is_empty()).then_some((name, endings))
                });
            }
            let Some(done) = jobs.join_next().await else { break };
            all.extend(done.ok().flatten());
        }
        all.sort();
        (!all.is_empty()).then_some(all)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn what_ffmpeg_says_is_read() {
        let list = "Demuxers:\n D. = Demuxing supported\n --\n D   aa   Audible AA\n D d lavfi  Libavfilter\n D  matroska,webm Matroska\n";
        let names: Vec<String> = parse_demuxer_names(list).into_iter().collect();
        assert_eq!(names, ["aa", "matroska,webm"]);
        let help = "Demuxer matroska,webm [Matroska / WebM]:\n    Common extensions: mkv,mk3d,mka,mks,webm.\n";
        assert_eq!(parse_common_extensions(help), ["mkv", "mk3d", "mka", "mks", "webm"]);
        assert!(parse_common_extensions("Demuxer x [X]:\n").is_empty());
    }

    #[tokio::test]
    async fn this_build_names_the_endings_it_reads() {
        let Some(t) = crate::tools::testing::tools().await else { return };
        let readers = t.reader_endings().await.unwrap();
        assert!(readers.iter().any(|(n, e)| n.starts_with("matroska") && e.iter().any(|e| e == "mkv")), "{readers:?}");
        assert!(t.build().await.unwrap().starts_with("ffmpeg version "));
    }
}
