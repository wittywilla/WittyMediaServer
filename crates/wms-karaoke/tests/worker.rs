// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The kept-running separator: its protocol, leaving, being started again and falling back to the
//! processor, with a shell program standing in for Demucs.

#![cfg(unix)]
#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::ffi::OsString;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use common::script;
use wms_karaoke::separate::Separation;
use wms_karaoke::worker::{Worker, WorkerCommand, WorkerError};
use wms_karaoke::{Accel, CommandLine, Error, Found, Origin};

/// Says READY, then for each job: a name with "crash" kills it, "bad" fails, "slow" hangs; on a
/// card (`-d cuda`) "card" fails and "boom" kills it; anything else is done.
const FAKE: &str = r#"
device="$2"
echo start >> "$3/starts"
echo "loading" >&2
echo READY
while read -r job; do
  input=$(printf '%s' "$job" | sed 's/.*"input":"\([^"]*\)".*/\1/')
  output=$(printf '%s' "$job" | sed 's/.*"output":"\([^"]*\)".*/\1/')
  case "$input" in
    *crash*) echo "segfault somewhere" >&2; exit 9 ;;
    *once*) if [ ! -e "$3/died" ]; then touch "$3/died"; exit 9; fi ;;
    *bad*) echo "FAIL the file is damaged"; continue ;;
    *slow*) sleep 30 ;;
    *card*) if [ "$device" = cuda ]; then echo "FAIL CUDA out of memory"; continue; fi ;;
    *boom*) if [ "$device" = cuda ]; then exit 134; fi ;;
  esac
  printf '40%%|####\r100%%|##########\n' >&2
  sleep 0.05
  echo "$device" > "$output/device"
  echo DONE 0.1
done
"#;

struct Rig {
    dir: tempfile::TempDir,
}

impl Rig {
    fn new() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        script(dir.path(), "fake.sh", FAKE);
        std::fs::create_dir(dir.path().join("out")).unwrap();
        Rig { dir }
    }

    fn args(&self, device: &str) -> Vec<OsString> {
        let p = |s: &str| self.dir.path().join(s).into_os_string();
        vec![p("fake.sh"), "-d".into(), device.into(), self.dir.path().into()]
    }

    fn command(&self, device: &str) -> WorkerCommand {
        WorkerCommand {
            program: "/bin/sh".into(),
            args: self.args(device),
            env: Vec::new(),
            path_first: Vec::new(),
            cwd: self.dir.path().to_path_buf(),
            low_priority: true,
        }
    }

    fn out(&self) -> String {
        self.dir.path().join("out").to_str().unwrap().to_owned()
    }

    async fn song(&self, w: &Worker, device: &str, name: &str) -> Result<(), WorkerError> {
        w.separate(&self.command(device), name, &self.out(), &|_| {}).await
    }

    fn found(&self, device: &str) -> Found {
        let words = ["/bin/sh", "x", "-d", device, "{input}", "{output}"].map(str::to_owned).to_vec();
        Found {
            name: "Demucs".into(),
            version: None,
            origin: Origin::Installed,
            command: CommandLine::from_words(words).unwrap(),
            env: Vec::new(),
            accel: Accel::parse(device),
            worker: Some(self.args(device)),
        }
    }
}

#[tokio::test]
async fn one_program_takes_song_after_song() {
    let rig = Rig::new();
    let w = Worker::new(Duration::from_secs(60));
    let seen = Mutex::new(Vec::new());
    for name in ["one.flac", "two \"quoted\".flac"] {
        let name = name.replace('"', "'");
        w.separate(&rig.command("cpu"), &name, &rig.out(), &|p| seen.lock().unwrap().push(p)).await.unwrap();
    }
    assert_eq!(w.starts(), 1);
    assert!(seen.lock().unwrap().contains(&100), "{seen:?}");
    // A failed song says why, and the program stays for the next.
    assert_eq!(rig.song(&w, "cpu", "bad.flac").await, Err(WorkerError::Song("the file is damaged".into())));
    rig.song(&w, "cpu", "three.flac").await.unwrap();
    assert_eq!(w.starts(), 1);
    // Another device means another program.
    rig.song(&w, "cuda", "four.flac").await.unwrap();
    assert_eq!(w.starts(), 2);
    w.stop().await;
    assert!(!w.running().await);
}

#[tokio::test]
async fn it_leaves_when_idle_and_is_started_again_when_it_dies() {
    let rig = Rig::new();
    let w = Worker::new(Duration::from_millis(200));
    rig.song(&w, "cpu", "one").await.unwrap();
    assert!(w.running().await);
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(!w.running().await, "it should have left");
    rig.song(&w, "cpu", "two").await.unwrap();
    assert_eq!(w.starts(), 2);
    let gone = rig.song(&w, "cpu", "crash").await.unwrap_err();
    assert!(matches!(&gone, WorkerError::Gone(why) if why.contains("segfault somewhere")), "{gone}");
    rig.song(&w, "cpu", "three").await.unwrap();
    assert_eq!(w.starts(), 3);
}

#[tokio::test]
async fn one_that_never_gets_ready_or_takes_too_long_is_given_up() {
    let rig = Rig::new();
    script(rig.dir.path(), "mute.sh", "sleep 30\n");
    let w = Worker::new(Duration::from_secs(60)).with_timeouts(Duration::from_millis(300), Duration::from_millis(500));
    let mut mute = rig.command("cpu");
    mute.args = vec![rig.dir.path().join("mute.sh").into()];
    let got = w.separate(&mute, "a", &rig.out(), &|_| {}).await.unwrap_err();
    assert!(got.to_string().contains("wasn't ready"), "{got}");
    mute.program = rig.dir.path().join("no-such-program");
    assert!(matches!(w.separate(&mute, "a", &rig.out(), &|_| {}).await, Err(WorkerError::Gone(_))));
    let got = rig.song(&w, "cpu", "slow").await.unwrap_err();
    assert!(got.to_string().contains("took over"), "{got}");
    assert!(!w.running().await);
}

async fn separate(rig: &Rig, w: &Worker, device: &str, name: &str) -> wms_karaoke::Result<String> {
    let progress = |_: u8| {};
    let s = Separation { worker: w, ffmpeg_dir: None, progress: &progress, timeout: Duration::from_secs(20) };
    let work = rig.dir.path().join("work");
    s.song(&rig.found(device), Path::new(name), &work).await?;
    Ok(std::fs::read_to_string(work.join("device")).unwrap().trim().to_owned())
}

#[tokio::test]
async fn a_song_that_fails_on_the_card_is_done_on_the_processor() {
    let rig = Rig::new();
    let w = Worker::new(Duration::from_secs(60));
    assert_eq!(separate(&rig, &w, "cuda", "plain").await.unwrap(), "cuda");
    assert_eq!(separate(&rig, &w, "cuda", "card").await.unwrap(), "cpu");
    assert_eq!(separate(&rig, &w, "cuda", "boom").await.unwrap(), "cpu");
    // The next song goes to the card again.
    assert_eq!(separate(&rig, &w, "cuda", "plain").await.unwrap(), "cuda");
    // On the processor a program that died is started once more; a damaged song just fails.
    assert_eq!(separate(&rig, &w, "cpu", "once").await.unwrap(), "cpu");
    let before = w.starts();
    assert!(matches!(separate(&rig, &w, "cpu", "bad").await, Err(Error::Song(why)) if why == "the file is damaged"));
    assert!(w.starts() <= before + 1);
    assert!(matches!(separate(&rig, &w, "cpu", "crash").await, Err(Error::Separator(_))));
}
