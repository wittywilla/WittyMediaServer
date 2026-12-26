// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A developer's tool that never ships. It packs release archives, and makes and uses the key that signs releases:
//! the updater installs one only when its checksum list (`wittymediaserver-<version>-SHA256SUMS.txt`) has a `.sig`
//! made with that key. See docs/PUBLISHING.md, "Signing releases".
//!
//! ```text
//! witty-release pack <folder> <out.zip|out.tar.gz>
//! witty-release keygen [--key file]     make the key (once), and print the public one
//! witty-release pubkey [--key file]     print the public key again
//! witty-release sign [--key file] [--expect wittymediaserver-1.2.3] <list>    write <list>.sig
//! witty-release verify <list>           check <list>.sig against the keys built into the server
//! ```
//!
//! The key file is `--key`, else `WMS_SIGNING_KEY`, else `~/.wms-signing/release.key`. It is never committed or shared.

mod own;
mod pack;
mod sign;

use std::{path::PathBuf, process::ExitCode};

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "witty-release", about = "Packs and signs WittyMediaServer releases")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Write an archive of a folder, with the right permissions on any build machine. Refused when a file in it names
    /// the home folder of whoever builds.
    Pack { folder: PathBuf, out: PathBuf },
    /// Make the release signing key, once.
    Keygen {
        #[arg(long)]
        key: Option<PathBuf>,
    },
    /// Print the public key of the signing key.
    Pubkey {
        #[arg(long)]
        key: Option<PathBuf>,
    },
    /// Sign checksum lists.
    Sign {
        #[arg(long)]
        key: Option<PathBuf>,
        /// Refuse a list naming anything but files of this release, such as wittymediaserver-1.2.3.
        #[arg(long)]
        expect: Option<String>,
        #[arg(required = true)]
        lists: Vec<PathBuf>,
    },
    /// Check signatures with the keys built into the server.
    Verify {
        #[arg(required = true)]
        lists: Vec<PathBuf>,
    },
}

/// Why nothing was done.
#[derive(Debug, thiserror::Error)]
enum Error {
    #[error(transparent)]
    Pack(#[from] pack::Error),
    #[error(transparent)]
    Sign(#[from] sign::Error),
}

fn run(command: Command) -> Result<(), Error> {
    match command {
        Command::Pack { folder, out } => pack::pack(&folder, &out)?,
        Command::Keygen { key } => {
            let path = sign::key_path(key)?;
            let public = sign::keygen(&path)?;
            println!("Private key written to {}\n", path.display());
            println!("Public key (put it in crates/wms-update/src/verify.rs as RELEASE_KEY):\n\n  {public}\n");
            println!("Back the private key file up now (a password manager or a USB stick kept safe).");
            println!("Without it you cannot sign updates that existing installs will accept.");
        }
        Command::Pubkey { key } => println!("{}", sign::public_text(&sign::load(&sign::key_path(key)?)?)),
        Command::Sign { key, expect, lists } => {
            let key = sign::load(&sign::key_path(key)?)?;
            for list in lists {
                println!("signed {}", sign::sign_file(&key, &list, expect.as_deref())?.display());
            }
        }
        Command::Verify { lists } => {
            for list in lists {
                sign::verify_file(&list, &wms_update::verify::trusted_keys())?;
                println!("good signature: {}", list.display());
            }
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("witty-release: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every call of this tool in the release workflow, as it is written there, is one the tool takes: a flag it
    /// doesn't know would leave a release unsigned.
    #[test]
    fn the_release_workflows_calls_are_understood() {
        let workflow = include_str!("../../../.github/workflows/release.yml");
        let mut seen = Vec::new();
        for line in workflow.lines() {
            let Some((_, arguments)) = line.trim().split_once("target/debug/witty-release ") else { continue };
            let argv =
                std::iter::once("witty-release").chain(arguments.split_whitespace().map(|a| a.trim_matches('"')));
            let cli = Cli::try_parse_from(argv).unwrap_or_else(|e| panic!("{arguments}: {e}"));
            seen.push(match cli.command {
                Command::Pack { .. } => "pack",
                Command::Sign { key, expect, .. } => {
                    assert!(key.is_some() && expect.is_some_and(|e| e.starts_with("wittymediaserver-")), "{arguments}");
                    "sign"
                }
                Command::Verify { .. } => "verify",
                Command::Keygen { .. } | Command::Pubkey { .. } => "key",
            });
        }
        assert_eq!(seen, ["pack", "sign", "verify"]);
    }
}
