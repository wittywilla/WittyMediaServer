// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Plain-language explanations of the failures people meet most. The first rule that matches wins, so the specific
//! ones come first.

use std::sync::LazyLock;

use regex_lite::Regex;
use serde::Serialize;

use crate::record::Record;

/// A failure in plain words, with what to do about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Explanation {
    /// A short name for the rule.
    pub id: &'static str,
    /// What happened, in a few words.
    pub title: &'static str,
    /// What it means.
    pub what: &'static str,
    /// What to do about it.
    pub fix: &'static str,
}

struct Rule {
    re: Regex,
    explanation: Explanation,
}

static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    let rule = |re: &str, id, title, what, fix| Rule {
        re: Regex::new(re).expect("a fixed pattern"),
        explanation: Explanation { id, title, what, fix },
    };
    vec![
        rule(
            r#"(?i)permission[= ]"?screen-recording|record the screen|screen ?capture.*(denied|permission|not permitted)|CGPreflightScreenCaptureAccess"#,
            "mac-screen-recording",
            "macOS hasn't let the server record the screen",
            "Emulators run on this Mac need Screen Recording permission to show their picture, and macOS hasn't given it.",
            "Open System Settings, Privacy & Security, Screen & System Audio Recording, turn it on for the program that runs the server, then start the server again.",
        ),
        rule(
            r#"(?i)permission[= ]"?accessibility|send key presses|CGPreflightPostEventAccess|accessibility permission"#,
            "mac-accessibility",
            "macOS hasn't let the server send input",
            "Emulators run on this Mac need Accessibility permission to receive key presses and controller input, and macOS hasn't given it.",
            "Open System Settings, Privacy & Security, Accessibility, turn it on for the program that runs the server, then start the server again.",
        ),
        rule(
            r#"(?i)no stem separator|stem separator.*(missing|not found)"#,
            "separator-missing",
            "No vocal separator is installed",
            "Karaoke needs Demucs, Spleeter or audio-separator to separate a song's vocals, and none was found.",
            "Install Demucs (pip install demucs) or Spleeter for the account that runs the server. Until then songs get an approximate instrumental.",
        ),
        rule(
            r#"(?i)peer-to-peer test step.*state=fail|no relay holds a place|peer-to-peer.*(couldn't|could not) (start|reach)"#,
            "p2p-unreachable",
            "Devices away from home can't reach this server over a private connection",
            "Computers outside your network couldn't connect directly, and no relay is carrying the connection.",
            "Turn on Relays in Settings, Remote Access, Private connections, or let your router map a port (UPnP or NAT-PMP). Repair's Features checks say which layer is stuck.",
        ),
        rule(
            r#"(?i)with an override|under (a manual )?override|override (set|installed)"#,
            "module-override",
            "A module is running under a manual override",
            "An administrator chose to skip a check this module would normally have to pass, such as its signature or the server version it needs.",
            "That's allowed, and recorded with who did it. Remove the override in Settings, Module store when a version that passes the checks is out.",
        ),
        rule(
            r#"(?i)every backup (of a channel )?failed|channels? failed (its|their) health check"#,
            "channel-failing",
            "A channel source isn't answering",
            "The playlist or tuner didn't give a working stream for these channels.",
            "Check the source's address and login in Live TV, Sources, or whether the subscription has ended.",
        ),
        rule(
            r#"(?i)CSS[- ]scrambled|\bAACS\b|\bBD\+|encrypted|copy protect"#,
            "encrypted",
            "This disc is copy-protected",
            "The image or folder is still encrypted. WittyMediaServer never decrypts anything, so it can't play it.",
            "Encrypted media isn't supported, and nothing here can change that. A disc or file without copy protection will play.",
        ),
        rule(
            r#"(?i)no space left|not enough space|disk full|ENOSPC|quota exceeded"#,
            "disk-full",
            "A disk is full",
            "Something couldn't be written because the disk has no room left.",
            "Free some space, or move the transcode folder to a bigger disk. Settings, WittyDiagnoser shows every folder's free space.",
        ),
        rule(
            r#"(?i)moov atom not found|invalid data found|could not find codec parameters|end of file.*header|truncat|corrupt|EBML header parsing failed|file format not recognized"#,
            "damaged-file",
            "This file looks damaged",
            "FFmpeg couldn't make sense of the file. It may be incomplete, damaged, or not really a video.",
            "Try the file in another program. If it fails there too, replace it. WittyDiagnoser can check the drive it is on.",
        ),
        rule(
            r#"(?i)(cannot load|failed to load|error loading).*(nvcuvid|nvenc|amf|libmfx|qsv|vaapi)|no nvenc capable|no capable devices|device creation failed|driver does not support|nvenc.*(error|failed)|hw(?:accel| encoder).*failed|h264_(?:nvenc|qsv|amf|vaapi)"#,
            "hw-encoder",
            "The graphics card's encoder failed",
            "Hardware transcoding was asked for, but the graphics card or its driver wouldn't do it.",
            "Update the graphics driver, or turn off this encoder in Settings, Transcoding. Software transcoding still works.",
        ),
        rule(
            r#"(?i)unknown encoder|encoder .* not found|decoder .* not found|no decoder|unsupported codec"#,
            "missing-codec",
            "FFmpeg can't handle this format",
            "This build of FFmpeg doesn't include what the file needs.",
            "Use a fuller FFmpeg: Settings, About shows which one is in use and WITTY_FFMPEG picks another.",
        ),
        rule(
            r#"(?i)ffmpeg not found|ffprobe not found|executable file not found|the program was not found"#,
            "missing-program",
            "A program it needs wasn't found",
            "FFmpeg, or another program the server runs, isn't where it was expected.",
            "Keep bin/ffmpeg next to the server, install it on the PATH, or set WITTY_FFMPEG.",
        ),
        rule(
            r#"(?i)database is locked|sqlite_busy"#,
            "db-busy",
            "The database was busy",
            "Too much was writing to the database at once, or another program has it open.",
            "Usually this passes. If it keeps happening, make sure the data folder is on a local disk, not a network drive, and no backup tool is holding it.",
        ),
        rule(
            r#"(?i)database disk image is malformed|disk i/o error|sqlite_corrupt|sqlite_ioerr"#,
            "db-damaged",
            "The database has a problem",
            "The disk holding the database failed a read or write, or the database file is damaged.",
            "Stop the server and copy the data folder somewhere safe, then run WittyDiagnoser on the data folder.",
        ),
        rule(
            r#"(?i)out of memory|cannot allocate memory|memory limit|ran out of memory"#,
            "memory",
            "It ran out of memory",
            "The computer didn't have enough free memory for this.",
            "Close other programs, or lower how many transcodes run at once in Settings, Transcoding.",
        ),
        rule(
            r#"(?i)too many open files|EMFILE"#,
            "file-limit",
            "Too many files open",
            "The system's limit on open files was reached.",
            "Raise the limit (ulimit -n, or LimitNOFILE in the service file) and restart the server.",
        ),
        rule(
            r#"(?i)address already in use|only one usage of each socket address|bind: "#,
            "port-busy",
            "The port is taken",
            "Another program, or another copy of the server, is already using this port.",
            "Stop the other program, or start this one on another port with --listen.",
        ),
        rule(
            r#"(?i)signature|files have changed since they were installed|not signed|verification failed|checksum"#,
            "verify-failed",
            "A download or module didn't pass its check",
            "What was downloaded or installed doesn't match its signature, so it wasn't used.",
            "Try again. If it keeps failing, check the connection, and reinstall the module from Settings, Module store.",
        ),
        rule(
            r#"(?i)(core|cores?\b).*(load|missing|not found|failed|no such)|the runner failed|game runner|wittyplay-game-runner|wittyplay-host|runner .*(crash|exit|invalid)|libretro|retro_load"#,
            "game-runner",
            "The game couldn't run",
            "The emulator core is missing or stopped, or it doesn't like this game file.",
            "Check the core is installed in Settings, Consoles & cores, and that the game file works in another emulator. The lines above show what the core said.",
        ),
        rule(
            r#"(?i)tuner|no signal|tune failed|no tuner|channel lock"#,
            "tuner",
            "The tuner had a problem",
            "A tuner didn't answer, is in use, or found no signal on this channel.",
            "Check the tuner is on and reachable, and that another program isn't using it. Settings, Live TV can scan again.",
        ),
        rule(
            r#"(?i)acme|certificate|x509|tls handshake|lets ?encrypt"#,
            "tls",
            "An HTTPS certificate problem",
            "A secure connection couldn't be made, or the certificate couldn't be renewed.",
            "Check the server's address and that the port is reachable from outside: Settings, Remote Access can test it.",
        ),
        rule(
            r#"(?i)upnp|nat-?pmp|pcp|port ?map|router"#,
            "router",
            "Your router didn't open the port",
            "Automatic port mapping failed, so the server may not be reachable from outside.",
            "Turn on UPnP on the router or forward the port by hand. Settings, Remote Access has a check.",
        ),
        rule(
            r#"(?i)account locked|too many (?:failed|attempts|sign)|locked out"#,
            "lockout",
            "Too many failed sign-ins",
            "Someone kept typing the wrong password, so sign-in waits for a while.",
            "Wait a few minutes. If it wasn't you, check who can reach this server.",
        ),
        rule(
            r#"(?i)permission denied|access is denied|operation not permitted|EACCES|EPERM"#,
            "permission",
            "The server wasn't allowed",
            "The account running the server doesn't have the rights for this file or folder.",
            "Give that account access to the folder. On a NAS or Docker, check the mount's user. WittyDiagnoser checks this for every library.",
        ),
        rule(
            r#"(?i)no such file|cannot find the (?:file|path)|file not found|not found on disk|ENOENT|path not found"#,
            "missing-file",
            "A file is missing",
            "The file or folder isn't there any more. A disk may be unplugged, or the file moved.",
            "Check the drive is connected, then scan the library again.",
        ),
        rule(
            r#"(?i)input/output error|i/o error|EIO|data error|cyclic redundancy|bad sector|unreadable"#,
            "io-error",
            "The disk couldn't read this",
            "The drive reported an error reading the data. This can mean it is failing.",
            "Back up what is on that drive soon, and run WittyDiagnoser's storage check on it.",
        ),
        rule(
            r#"(?i)MEDIA_ERR|media error|hls.*(fatal|error)|manifest(?:load|parsing)|bufferstall|player error|decode error"#,
            "player",
            "The player gave up",
            "The app couldn't load or decode the stream.",
            "Try again, or try lowering the quality. The lines with the same session show what the server was doing at that moment.",
        ),
        rule(
            r#"(?i)connection refused|no such host|i/o timeout|network is unreachable|connection reset|timeout|deadline exceeded|tls: |EOF$"#,
            "network",
            "A connection failed",
            "Something on the network didn't answer: a website, a tuner or another device.",
            "Check that device and the internet connection. This often passes by itself.",
        ),
        rule(
            r#"(?i)a part of the server crashed|panic"#,
            "crash",
            "Part of the server crashed",
            "A bug stopped one task. The server caught it and carried on.",
            "Send the support bundle with your bug report. It is in Settings, WittyLog.",
        ),
    ]
});

/// Finds an explanation for a record, if there is one. Looks at the message and at what an error or a process said.
pub fn explain(rec: &Record) -> Option<Explanation> {
    let mut text = rec.msg.clone();
    for (k, v) in &rec.attrs {
        match k.as_str() {
            "err" | "error" | "stderr" | "reason" | "panic" | "output" | "kind" => {
                text.push('\n');
                let start = v.len().saturating_sub(8 << 10);
                let start = (start..=v.len()).find(|i| v.is_char_boundary(*i)).unwrap_or(v.len());
                text.push_str(&v[start..]);
            }
            "permission" | "state" => {
                text.push(' ');
                text.push_str(k);
                text.push('=');
                text.push_str(v);
            }
            _ => {}
        }
    }
    explain_text(&text)
}

/// Finds an explanation for some text.
pub fn explain_text(text: &str) -> Option<Explanation> {
    RULES.iter().find(|r| r.re.is_match(text)).map(|r| r.explanation.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::Level;

    #[test]
    fn common_failures_are_recognised() {
        for (text, id) in [
            ("write failed: No space left on device", "disk-full"),
            ("moov atom not found", "damaged-file"),
            ("listen tcp: address already in use", "port-busy"),
            ("open x: permission denied", "permission"),
            ("dial tcp: connection refused", "network"),
            ("database is locked", "db-busy"),
            ("h264_nvenc failed", "hw-encoder"),
        ] {
            assert_eq!(explain_text(text).map(|e| e.id), Some(id), "{text}");
        }
        assert!(explain_text("all went well").is_none());
    }

    #[test]
    fn the_first_match_wins_and_attributes_count() {
        // "encrypted" comes before the network rule.
        assert_eq!(explain_text("disc is encrypted, connection reset").map(|e| e.id), Some("encrypted"));
        let mut r = Record::new(Level::Error, "transcode", "ffmpeg stopped");
        r.attrs.push(("stderr".into(), "Invalid data found when processing input".into()));
        assert_eq!(explain(&r).map(|e| e.id), Some("damaged-file"));
    }

    #[test]
    fn every_rule_compiles_and_speaks() {
        assert!(RULES.len() >= 28);
        for r in RULES.iter() {
            assert!(!r.explanation.what.is_empty() && !r.explanation.fix.is_empty());
        }
    }
}
