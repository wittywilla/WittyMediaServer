// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `wittymediaserver logs zip` and `logs sanitize <file>`. Both work without a running server and with a database
//! that can't be read, and send nothing anywhere.

use std::{
    fs::File,
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::{Args, Subcommand};
use wms_log::{
    bundle::{self, BundleFile, BundleOptions, MAX_DAYS},
    sanitize::Known,
};

/// The `logs` commands.
#[derive(Debug, Subcommand)]
pub enum LogsCommand {
    /// Makes a ZIP of recent logs and crash reports to send when asking for help. Names, addresses, titles and paths
    /// are replaced by placeholders unless `--raw` is given. Nothing is sent anywhere.
    Zip(ZipArgs),
    /// Makes a copy of a text log with names, addresses, titles and paths replaced by placeholders.
    Sanitize(SanitizeArgs),
}

/// Options of `logs zip`.
#[derive(Debug, Args)]
pub struct ZipArgs {
    #[command(flatten)]
    options: wms_config::Options,
    /// Where to write the ZIP. Default: a dated name in the current folder.
    #[arg(short = 'o', long = "output", value_name = "FILE")]
    output: Option<PathBuf>,
    /// How many days of logs, 1 to 14.
    #[arg(long, default_value_t = bundle::DEFAULT_DAYS, value_parser = clap::value_parser!(u32).range(1..=i64::from(MAX_DAYS)))]
    days: u32,
    /// Keep file names, account names and addresses as they are.
    #[arg(long)]
    raw: bool,
}

/// Options of `logs sanitize`.
#[derive(Debug, Args)]
pub struct SanitizeArgs {
    #[command(flatten)]
    options: wms_config::Options,
    /// Where to write the copy. Default: the file's name with `.sanitized` before the end.
    #[arg(short = 'o', long = "output", value_name = "FILE")]
    output: Option<PathBuf>,
    /// The text log to copy.
    file: PathBuf,
}

/// Runs a `logs` command. Prints plain sentences; the exit code says whether it worked.
pub fn run(command: LogsCommand) -> ExitCode {
    ExitCode::from(run_code(command))
}

/// [`run`] as a plain number, for a program that ends with the code itself.
pub fn run_code(command: LogsCommand) -> u8 {
    let result = match command {
        LogsCommand::Zip(a) => zip(&a),
        LogsCommand::Sanitize(a) => sanitize(&a),
    };
    match result {
        Ok(text) => {
            println!("{text}");
            0
        }
        Err(text) => {
            eprintln!("{text}");
            1
        }
    }
}

/// What the database can say by name, read gently: a database that can't be opened gives nothing, and the bundle is
/// made all the same.
pub fn known_from_database(data: &Path) -> Known {
    let mut k = Known::default();
    k.folders.push(data.display().to_string());
    if let Some(parent) = data.parent() {
        k.folders.push(parent.display().to_string());
    }
    let file = data.join(wms_db::FILE);
    let Ok(conn) =
        wms_db::rusqlite::Connection::open_with_flags(&file, wms_db::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
    else {
        return k;
    };
    let names = |sql: &str| -> Vec<String> {
        let Ok(mut st) = conn.prepare(sql) else { return Vec::new() };
        st.query_map([], |r| r.get::<_, String>(0)).map(|rows| rows.flatten().collect()).unwrap_or_default()
    };
    k.users = names("SELECT name FROM accounts");
    k.libraries = names("SELECT name FROM libraries");
    k.folders.extend(names("SELECT path FROM library_folders"));
    k
}

fn config(options: wms_config::Options) -> Result<wms_config::Config, String> {
    wms_config::Config::load(options).map_err(|e| e.to_string())
}

/// Where the logs and crash reports from before each reset are: in the copies resets made, the last three, newest first.
/// A log folder outside the data folder wasn't put in the copy.
pub(crate) fn earlier_logs(data: &Path, logs: &Path) -> Vec<bundle::Earlier> {
    let inside = logs.strip_prefix(data).ok();
    let mut copies: Vec<_> = std::fs::read_dir(data)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .filter(|(name, _)| name.starts_with("before-reset-"))
        .collect();
    copies.sort_by(|a, b| b.0.cmp(&a.0));
    copies.truncate(3);
    let of = |(name, path): (String, PathBuf)| bundle::Earlier {
        name,
        logs: inside.map(|logs| path.join(logs)),
        crashes: Some(path.join("crash")),
    };
    copies.into_iter().map(of).collect()
}

/// Makes the support bundle described by `args`.
fn zip(a: &ZipArgs) -> Result<String, String> {
    let options = wms_config::Options {
        config: a.options.config.clone(),
        data_dir: a.options.data_dir.clone(),
        log_dir: a.options.log_dir.clone(),
        ..wms_config::Options::default()
    };
    let cfg = config(options)?;
    let out = a.output.clone().unwrap_or_else(|| PathBuf::from(bundle::default_name()));
    let known = known_from_database(&cfg.data_dir);
    let mut opts = BundleOptions { days: a.days, sanitize: !a.raw, known, ..BundleOptions::default() };
    let info = serde_json::to_vec_pretty(&crate::machine::read_info()).unwrap_or_default();
    opts.extra.push(BundleFile {
        name: "machine.json".into(),
        description: "What this machine is".into(),
        data: info,
        plain: vec!["os".into(), "name".into()],
    });
    opts.earlier = earlier_logs(&cfg.data_dir, &cfg.log_dir);
    let file = File::create_new(&out).map_err(|e| format!("{} can't be written: {e}", out.display()))?;
    let crash = cfg.data_dir.join("crash");
    let sum = bundle::write_bundle(&cfg.log_dir, &crash, &opts, file).map_err(|e| e.to_string())?;
    let how = if a.raw {
        "as they are (names, accounts and addresses kept)"
    } else {
        "with names, addresses, titles and paths replaced"
    };
    Ok(format!(
        "Wrote {} ({} files, {} bytes), {how}. Nothing was sent anywhere.",
        out.display(),
        sum.parts.len(),
        sum.total
    ))
}

/// Makes a sanitized copy of one text log.
fn sanitize(a: &SanitizeArgs) -> Result<String, String> {
    let out = a.output.clone().unwrap_or_else(|| {
        let mut name = a.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "log".into());
        name.push_str(".sanitized");
        a.file.with_file_name(name)
    });
    let known = config(wms_config::Options {
        config: a.options.config.clone(),
        data_dir: a.options.data_dir.clone(),
        ..wms_config::Options::default()
    })
    .map(|c| known_from_database(&c.data_dir))
    .unwrap_or_default();
    let counts = bundle::sanitize_file(&a.file, &out, known).map_err(|e| e.to_string())?;
    let total: usize = counts.values().sum();
    Ok(format!("Wrote {}: {total} places were replaced.", out.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct Cli {
        #[command(subcommand)]
        logs: LogsCommand,
    }

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("logs").chain(args.iter().copied()))
    }

    #[test]
    fn days_are_one_to_fourteen() {
        assert!(parse(&["zip", "--days", "0"]).is_err());
        assert!(parse(&["zip", "--days", "15"]).is_err());
        assert!(parse(&["zip", "--days", "14", "--raw", "-o", "x.zip"]).is_ok());
    }

    #[test]
    fn zip_raw_keeps_names_and_a_broken_database_does_not_stop_it() {
        let d = tempfile::tempdir().expect("dir");
        let data = d.path().join("data");
        std::fs::create_dir_all(data.join("logs")).expect("logs");
        std::fs::write(data.join(wms_db::FILE), "this is not a database").expect("db");
        let today = wms_log::writer::day_of(jiff::Timestamp::now());
        let line = r#"{"time":"2026-01-01T00:00:00Z","level":"info","cat":"auth","msg":"signed in","user":"zed","ip":"198.51.100.4"}"#;
        std::fs::write(data.join("logs").join(wms_log::writer::file_name(today, 1)), format!("{line}\n")).expect("log");
        let out = d.path().join("raw.zip");
        let cli = parse(&["zip", "--data", data.to_str().expect("utf8"), "--raw", "-o", out.to_str().expect("utf8")])
            .expect("parse");
        let LogsCommand::Zip(a) = cli.logs else { panic!("zip") };
        let said = zip(&a).expect("zip");
        assert!(said.contains("Nothing was sent"));
        let mut z = zip::ZipArchive::new(File::open(&out).expect("open")).expect("zip file");
        let mut text = String::new();
        let name = (0..z.len())
            .map(|i| z.by_index(i).expect("e").name().map(|n| n.to_string()).unwrap_or_default())
            .find(|n| n.starts_with("logs/"))
            .expect("a log");
        std::io::Read::read_to_string(&mut z.by_name(&name).expect("entry"), &mut text).expect("text");
        assert!(text.contains("198.51.100.4") && text.contains("zed"));
    }

    #[test]
    fn logs_from_before_a_reset_are_found_where_the_reset_put_them() {
        let d = tempfile::tempdir().expect("dir");
        for name in ["before-reset-20261101-120000", "before-reset-20261102-120000", "backups"] {
            std::fs::create_dir_all(d.path().join(name)).expect("folder");
        }
        let found = earlier_logs(d.path(), &d.path().join("logs"));
        let names: Vec<_> = found.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["before-reset-20261102-120000", "before-reset-20261101-120000"]);
        assert_eq!(found[0].logs, Some(d.path().join("before-reset-20261102-120000/logs")));
        assert_eq!(earlier_logs(d.path(), Path::new("/elsewhere"))[0].logs, None);
    }

    #[test]
    fn sanitizing_a_file_hides_places() {
        let d = tempfile::tempdir().expect("dir");
        let data = d.path().join("data");
        std::fs::create_dir_all(&data).expect("data");
        let input = d.path().join("my.log");
        std::fs::write(&input, "client 198.51.100.4 token=abc123 opened /srv/films/a.mkv\n").expect("write");
        let cli =
            parse(&["sanitize", "--data", data.to_str().expect("utf8"), input.to_str().expect("utf8")]).expect("parse");
        let LogsCommand::Sanitize(a) = cli.logs else { panic!("sanitize") };
        sanitize(&a).expect("sanitize");
        let out = std::fs::read_to_string(d.path().join("my.log.sanitized")).expect("copy");
        assert!(!out.contains("198.51.100.4") && !out.contains("abc123") && !out.contains("films"), "{out}");
    }
}
