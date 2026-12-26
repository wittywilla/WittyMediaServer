// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `wittyinfo` makes, checks and edits `.wittyinfo` files (docs/formats/wittyinfo-2.md) without a server. It never runs
//! anything a file holds, and `edit` listens on 127.0.0.1 only, with a key in the address.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{CommandFactory, Parser, Subcommand};
use witty_format::limits::MAX_IMAGE;
use witty_format::share::{Along, summary};
use witty_format::{Package, WITTYAUDIO, WITTYINFO};
use wittyinfo::files::{self, FileError};
use wittyinfo::identity::{Video, match_video};
use wittyinfo::{edit, probe};

const USAGE: &str = "wittyinfo makes, checks and edits .wittyinfo files.

  wittyinfo new <video>                    start one beside a video
  wittyinfo new --show <folder>            start a show's defaults (--season N for a season's)
  wittyinfo show <file>                    what one holds, in words
  wittyinfo check <file>...                check files; every problem is listed
  wittyinfo unpack <file> <folder>         unpack, to change manifest.json by hand
  wittyinfo pack <folder> <file>           pack again, checked
  wittyinfo image [--add] <file> <role> <picture>
                                           put the picture shown for a role; --add puts another
                                           after it; images/<name> shows that one first;
                                           -images/<name> takes one out, - takes them all out;
                                           roles: poster backdrop logo thumb banner clearart disc
                                           square front back artist and others (the format)
  wittyinfo share <file> <copy>            make a copy to give to others, and say what is in it:
                                           without other programs' data, notes, names, and
                                           pictures and texts that aren't free to pass on
                                           (--with-all-pictures-and-texts, --with-notes, --with-names)
  wittyinfo match <file> <video>           does it fit this cut of the video?
  wittyinfo edit <video or file>           the editor, in a browser on this computer
                                           (--port <number>, --no-open)
  wittyinfo version
  wittyinfo help

Options of new: --author <name> (or WITTYINFO_AUTHOR), --duration <seconds>, --force.

The format: docs/formats/wittyinfo-2.md. ffprobe (from FFmpeg) is used to read a video's
length and chapters when it is on the PATH, or named with --ffprobe or WITTYINFO_FFPROBE.
";

#[derive(Parser)]
#[command(name = "wittyinfo", override_help = USAGE, disable_help_subcommand = true)]
struct Cli {
    /// Say the version.
    #[arg(short = 'v', long = "version")]
    version: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Start a file beside a video, or a show's or season's defaults.
    New {
        /// The video, or a disc folder.
        #[arg(required_unless_present = "show", conflicts_with = "show")]
        video: Option<PathBuf>,
        /// A show's folder: start its show.wittyinfo.
        #[arg(long, value_name = "FOLDER")]
        show: Option<PathBuf>,
        /// With --show: start this season's defaults instead.
        #[arg(long, requires = "show", conflicts_with = "video", value_parser = clap::value_parser!(u32).range(..=9999))]
        season: Option<u32>,
        /// Who is making it.
        #[arg(long)]
        author: Option<String>,
        /// Replace a file that is there already.
        #[arg(long)]
        force: bool,
        /// The video's length in seconds, when ffprobe isn't there.
        #[arg(long, value_name = "SECONDS", value_parser = length)]
        duration: Option<f64>,
        /// The ffprobe program to use.
        #[arg(long, value_name = "PROGRAM")]
        ffprobe: Option<PathBuf>,
    },
    /// What a file holds, in words.
    Show { file: PathBuf },
    /// Check files; every problem is listed.
    Check {
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Unpack into a new or empty folder.
    Unpack { file: PathBuf, folder: PathBuf },
    /// Pack a folder again, checked.
    Pack { folder: PathBuf, file: PathBuf },
    /// Change the pictures for a role.
    Image {
        /// Put another picture after the ones there.
        #[arg(long)]
        add: bool,
        file: PathBuf,
        role: String,
        /// A picture to put in, images/<name> to show first, -images/<name> to take out, or - for all.
        #[arg(allow_hyphen_values = true)]
        picture: String,
    },
    /// Make a copy to give to others, and say what is in it.
    Share {
        file: PathBuf,
        copy: PathBuf,
        /// Also pictures, subtitles, lyrics and texts without a free licence. These may belong to someone else.
        #[arg(long)]
        with_all_pictures_and_texts: bool,
        /// Also the file's notes.
        #[arg(long)]
        with_notes: bool,
        /// Also the names of the people who made it.
        #[arg(long)]
        with_names: bool,
    },
    /// Does a file fit this cut of the video?
    Match {
        file: PathBuf,
        video: PathBuf,
        /// The ffprobe program to use.
        #[arg(long, value_name = "PROGRAM")]
        ffprobe: Option<PathBuf>,
    },
    /// The editor, in a browser on this computer.
    Edit {
        /// A video, a song, or a .wittyinfo or .wittyaudio.
        target: PathBuf,
        /// The port to listen on (0: any free one).
        #[arg(long, default_value_t = 0)]
        port: u16,
        /// Don't open a browser; only print the address.
        #[arg(long)]
        no_open: bool,
        /// The ffprobe program to use.
        #[arg(long, value_name = "PROGRAM")]
        ffprobe: Option<PathBuf>,
    },
    /// Say the version.
    Version,
    /// Say what the commands are.
    Help,
}

fn length(s: &str) -> Result<f64, String> {
    witty_format::time::parse_clock(s)
        .filter(|v| *v > 0.0 && *v <= 7.0 * 86_400.0)
        .ok_or_else(|| "a length is a number of seconds (or h:mm:ss) up to 7 days".to_owned())
}

/// Printing that doesn't panic when the reader has gone (`wittyinfo show x | head`).
fn say(line: impl std::fmt::Display) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

fn warn(line: impl std::fmt::Display) {
    let _ = writeln!(std::io::stderr(), "wittyinfo: {line}");
}

/// A video with its length as far as it can be known.
fn look(path: &Path, ffprobe: Option<&Path>, duration: Option<f64>) -> Result<Video, FileError> {
    let mut video = Video::look(path).map_err(|source| FileError::Io { path: path.to_path_buf(), source })?;
    match duration {
        Some(d) => video.duration = d,
        None => match probe::probe(ffprobe, path) {
            Ok(p) if p.duration > 0.0 => video.duration = p.duration,
            Ok(_) => warn("ffprobe didn't say how long the video is."),
            Err(e) => warn(e),
        },
    }
    Ok(video)
}

#[allow(clippy::too_many_arguments)]
fn new(
    video: Option<PathBuf>,
    show: Option<PathBuf>,
    season: Option<u32>,
    author: Option<String>,
    force: bool,
    duration: Option<f64>,
    ffprobe: Option<PathBuf>,
) -> Result<(), FileError> {
    let start = |format, scope: &str, season: Option<u32>| {
        let mut x = Package::new(format);
        x.change(|m| {
            m.insert("scope".into(), scope.into());
            if let Some(n) = season {
                m.insert("season".into(), n.into());
            }
        })
        .map(|()| x)
    };
    let (mut x, out) = if let Some(folder) = show {
        if !folder.is_dir() {
            return Err(FileError::Said(format!("{} isn't a folder", folder.display())));
        }
        match season {
            Some(n) => (start(&WITTYINFO, "season", Some(n))?, folder.join(format!("season{n:02}.wittyinfo"))),
            None => (start(&WITTYINFO, "show", None)?, folder.join("show.wittyinfo")),
        }
    } else {
        // Clap requires one of the two.
        let video = video.unwrap_or_default();
        let out = files::sidecar_for(&video);
        let found = look(&video, ffprobe.as_deref(), duration)?;
        let song = files::is_song(&video) && !video.is_dir();
        let mut x = if song { start(&WITTYAUDIO, "song", None)? } else { start(&WITTYINFO, "item", None)? };
        match found.cut() {
            Some(cut) => x.change(|m| {
                m.insert("cuts".into(), vec![cut].into());
            })?,
            None => warn(
                "the video's length isn't known, so the cut can't be checked later. Give it with --duration <seconds>, or name ffprobe with --ffprobe.",
            ),
        }
        (x, out)
    };
    if out.symlink_metadata().is_ok() && !force {
        return Err(FileError::Said(format!("{} is there already (--force replaces it)", out.display())));
    }
    files::write_info(&out, &mut x, author.as_deref())?;
    say(format_args!("Made {}", out.display()));
    Ok(())
}

fn check(paths: &[PathBuf]) -> Result<(), FileError> {
    let mut bad = 0;
    for p in paths {
        let problems = match files::read_info(p) {
            Ok(x) => x.doc.report.problems,
            Err(FileError::Info(e)) => e.0,
            Err(e) => {
                bad += 1;
                say(format_args!("{}: {e}", p.display()));
                continue;
            }
        };
        if problems.is_empty() {
            say(format_args!("{}: fine", p.display()));
            continue;
        }
        bad += 1;
        say(format_args!("{}: {} problem(s)", p.display(), problems.len()));
        for problem in problems {
            // A member's name may hold anything: show it without what would drive the terminal.
            say(format_args!("   {}", problem.to_string().escape_debug()));
        }
    }
    if bad > 0 {
        return Err(FileError::Said(format!("{bad} of {} can't be used", paths.len())));
    }
    Ok(())
}

fn image(file: &Path, role: &str, what: &str, add: bool) -> Result<(), FileError> {
    let mut x = files::read_info(file)?;
    if what == "-" {
        x.remove_pictures(role, None)?;
    } else if let Some(name) = what.strip_prefix('-').filter(|n| n.starts_with("images/")) {
        x.remove_pictures(role, Some(name))?;
    } else if what.starts_with("images/") && (x.files.contains_key(what) || !Path::new(what).exists()) {
        x.first_picture(role, what)?;
    } else {
        x.put_picture(role, files::read_bytes(Path::new(what), MAX_IMAGE)?, add)?;
    }
    files::write_info(file, &mut x, None)
}

fn run(command: Command) -> Result<ExitCode, FileError> {
    match command {
        Command::New { video, show, season, author, force, duration, ffprobe } => {
            new(video, show, season, author, force, duration, ffprobe)?;
        }
        Command::Show { file } => {
            let _ = write!(std::io::stdout(), "{}", wittyinfo::describe::describe(&files::read_info(&file)?));
        }
        Command::Check { files } => check(&files)?,
        Command::Unpack { file, folder } => {
            let n = files::unpack(&files::read_info(&file)?, &folder)?;
            say(format_args!("Unpacked {n} file(s) into {}", folder.display()));
        }
        Command::Pack { folder, file } => {
            let mut x = files::read_folder(&folder)?;
            files::write_info(&file, &mut x, None)?;
            say(format_args!("Packed {}", file.display()));
        }
        Command::Share { file, copy, with_all_pictures_and_texts, with_notes, with_names } => {
            if copy.symlink_metadata().is_ok() {
                return Err(FileError::Said(format!("{} is there already", copy.display())));
            }
            let along = Along { unlicensed: with_all_pictures_and_texts, notes: with_notes, names: with_names };
            let x = files::read_info(&file)?.to_share(along)?;
            files::write_atomic(&copy, &x.to_bytes()?)?;
            // What a file says is shown without what would drive the terminal.
            let inside: String = summary(&x.doc).chars().filter(|c| !c.is_control()).collect();
            say(format_args!("Made {}\n{inside}", copy.display()));
        }
        Command::Image { add, file, role, picture } => image(&file, &role, &picture, add)?,
        Command::Match { file, video, ffprobe } => {
            let x = files::read_info(&file)?;
            let m = match_video(&x.doc, &look(&video, ffprobe.as_deref(), None)?);
            if m.message.is_empty() {
                say(m.result);
            } else {
                say(format_args!("{}: {}", m.result, m.message));
            }
            if !m.usable {
                return Ok(ExitCode::from(3));
            }
        }
        Command::Edit { target, port, no_open, ffprobe } => {
            edit::run(&edit::Options { target, port, open: !no_open, ffprobe })?;
        }
        Command::Version => say(concat!("wittyinfo ", env!("CARGO_PKG_VERSION"))),
        Command::Help => {
            let _ = write!(std::io::stdout(), "{USAGE}");
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let command = match cli {
        Cli { version: true, .. } => Command::Version,
        Cli { command: Some(c), .. } => c,
        Cli { command: None, .. } => {
            let _ = write!(std::io::stderr(), "{}", Cli::command().render_help());
            return ExitCode::from(2);
        }
    };
    run(command).unwrap_or_else(|e| {
        warn(e);
        ExitCode::FAILURE
    })
}
