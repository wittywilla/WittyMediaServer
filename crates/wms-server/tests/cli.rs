// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The program's command line, run as a person would.

use std::process::{Command, Output};

/// The program, with nothing of the real computer's to read or touch: every folder it looks for is in `dir`.
fn program(dir: &std::path::Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_wittymediaserver"));
    command
        .env_clear()
        .env("HOME", dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        // Windows keeps the user's folders in these, and needs its own folder to start a program.
        .env("APPDATA", dir.join("AppData/Roaming"))
        .env("LOCALAPPDATA", dir.join("AppData/Local"))
        .env("WITTY_POINTER_FILE", dir.join("pointer.toml"));
    if let Some(root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", root);
    }
    command
}

fn run(args: &[&str]) -> Output {
    let dir = tempfile::tempdir().expect("folder");
    let out = program(dir.path()).args(args).output().expect("the program runs");
    drop(dir);
    out
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn the_version_is_printed() {
    for args in [&["version"][..], &["--version"], &["-v"]] {
        let out = run(args);
        assert!(out.status.success(), "{args:?}");
        assert_eq!(text(&out.stdout).trim(), concat!("wittymediaserver ", env!("CARGO_PKG_VERSION")), "{args:?}");
    }
}

#[test]
fn help_lists_the_commands() {
    for args in [&["help"][..], &["--help"], &["-h"]] {
        let out = run(args);
        assert!(out.status.success(), "{args:?}");
        let shown = text(&out.stdout);
        for word in [
            "serve",
            "version",
            "config",
            "reset-2fa",
            "reset-password",
            "--listen",
            "--data",
            "--watch-stdin",
            "--memory-limit",
        ] {
            assert!(shown.contains(word), "{args:?} lacks {word}:\n{shown}");
        }
    }
}

#[test]
fn a_misspelt_command_is_refused_and_starts_nothing() {
    let out = run(&["serv"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(text(&out.stderr).contains("serv"));
}

#[test]
fn the_disc_commands_point_at_the_modules() {
    for command in ["disc", "dvd", "bluray", "cd"] {
        let out = run(&[command, "--anything", "x"]);
        assert_eq!(out.status.code(), Some(2), "{command}");
        let said = text(&out.stderr);
        assert!(said.contains("wittydvd") && said.contains(command), "{said}");
    }
}

#[test]
fn a_bad_setting_stops_the_start_in_words() {
    let out = run(&["serve", "--max-connections", "3"]);
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("max-connections must be at least 16"), "{}", text(&out.stderr));
}

#[test]
fn config_init_writes_a_starter_that_config_path_then_reads() {
    let dir = tempfile::tempdir().expect("folder");
    let program = |args: &[&str]| {
        program(dir.path())
            .args(args)
            .env("WITTY_DATA_DIR", dir.path().join("data"))
            .output()
            .expect("the program runs")
    };
    let first = program(&["config", "init"]);
    assert!(first.status.success(), "{}", text(&first.stderr));
    let again = program(&["config", "init"]);
    assert!(!again.status.success());
    assert!(text(&again.stderr).contains("already there"));
    let shown = program(&["config", "path"]);
    assert!(shown.status.success(), "{}", text(&shown.stderr));
    assert!(text(&shown.stdout).contains("Port:        9797"));
}

#[test]
fn config_port_shows_the_port_saves_one_and_says_what_outranks_it() {
    let dir = tempfile::tempdir().expect("folder");
    let program = |args: &[&str], listen: Option<&str>| {
        let mut command = program(dir.path());
        command.args(args).env("WITTY_DATA_DIR", dir.path().join("data"));
        if let Some(listen) = listen {
            command.env("WITTY_LISTEN", listen);
        }
        command.output().expect("the program runs")
    };
    assert!(text(&program(&["config", "port"], None).stdout).starts_with("9797 (nothing sets it"));
    // A port that was free a moment ago: a busy one is refused.
    let free = std::net::TcpListener::bind("[::]:0").and_then(|l| l.local_addr()).expect("a free port").port();
    let saved = program(&["config", "port", &free.to_string()], None);
    assert!(saved.status.success(), "{}", text(&saved.stderr));
    let shown = text(&program(&["config", "port"], None).stdout);
    assert!(shown.starts_with(&format!("{free} (set in ")), "{shown}");
    for bad in ["0", "65536", "http"] {
        assert!(!program(&["config", "port", bad], None).status.success(), "{bad}");
    }
    let outranked = program(&["config", "port", "9000"], Some("127.0.0.1:9123"));
    assert!(!outranked.status.success());
    assert!(text(&outranked.stderr).contains("WITTY_LISTEN"), "{}", text(&outranked.stderr));
    assert!(text(&program(&["config", "port"], None).stdout).starts_with(&free.to_string()), "nothing was saved");
}

#[test]
fn setup_after_an_update_says_nothing_waits_on_a_fresh_folder() {
    let dir = tempfile::tempdir().expect("folder");
    let data = dir.path().join("data");
    let out =
        program(dir.path()).args(["setup", "--post-update", "--data"]).arg(&data).output().expect("the program runs");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("Nothing waits"), "{}", text(&out.stdout));
}

#[test]
fn setup_without_the_flag_points_at_the_browser_and_help_prints_usage() {
    let plain = run(&["setup"]);
    assert_eq!(plain.status.code(), Some(2));
    assert!(text(&plain.stderr).contains("web browser"), "{}", text(&plain.stderr));
    let help = run(&["setup", "--post-update", "--help"]);
    assert!(help.status.success());
    assert!(text(&help.stdout).contains("--remove-all"));
}

#[test]
fn an_unknown_module_is_refused_in_words() {
    let dir = tempfile::tempdir().expect("folder");
    let out = program(dir.path())
        .args(["setup", "--post-update", "--remove", "nothing-here", "--data"])
        .arg(dir.path().join("data"))
        .output()
        .expect("the program runs");
    assert!(!out.status.success());
}

#[test]
fn a_dry_run_uninstall_changes_nothing() {
    let dir = tempfile::tempdir().expect("folder");
    let keep = dir.path().join("data");
    std::fs::create_dir_all(&keep).expect("folder");
    std::fs::write(keep.join("server.db"), b"x").expect("file");
    let out = program(dir.path()).args(["uninstall", "--dry-run", "--keep-data"]).output().expect("the program runs");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(keep.join("server.db").exists());
    let bad =
        program(dir.path()).args(["--uninstall", "--remove-data", "--keep-data", "--dry-run"]).output().expect("runs");
    assert!(!bad.status.success());
}

#[test]
fn securing_service_data_needs_exactly_one_folder() {
    let out = run(&["--secure-service-data"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("usage"));
}

/// The program with its data folder inside `dir`, which exists and is empty.
fn in_data(dir: &std::path::Path) -> Command {
    let data = dir.join("data");
    std::fs::create_dir_all(&data).expect("data folder");
    let mut command = program(dir);
    command.env("WITTY_DATA_DIR", &data);
    command
}

#[test]
fn doctor_lists_its_checks() {
    let out = run(&["doctor", "list"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).lines().count() > 5, "{}", text(&out.stdout));
}

#[test]
fn doctor_looks_at_an_empty_data_folder_and_says_so_in_json() {
    let dir = tempfile::tempdir().expect("folder");
    let out = in_data(dir.path()).args(["doctor", "--json"]).output().expect("the program runs");
    // 0 nothing needs attention, 1 something does; 2 means it could not run.
    assert!(matches!(out.status.code(), Some(0 | 1)), "{:?} {}", out.status, text(&out.stderr));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).expect("a JSON report");
    assert!(report.is_object(), "{report}");
    // Looking changes nothing and starts no server: the folder holds no database and no lock.
    assert!(!dir.path().join("data").join("wms.db").exists());
}

#[test]
fn doctor_treats_a_missing_data_folder_as_a_new_install_and_makes_nothing() {
    let dir = tempfile::tempdir().expect("folder");
    let missing = dir.path().join("nowhere");
    let out = program(dir.path()).arg("doctor").arg("--data").arg(&missing).output().expect("the program runs");
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("no database yet"), "{}", text(&out.stdout));
    assert!(!missing.exists(), "only looking, so nothing is made");
}

#[test]
fn hardware_without_ffmpeg_says_so_and_exits_with_two() {
    let dir = tempfile::tempdir().expect("folder");
    let out = program(dir.path())
        .args(["hardware", "--json", "--ffmpeg"])
        .arg(dir.path().join("no-such-ffmpeg"))
        .output()
        .expect("the program runs");
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("FFmpeg"), "{}", text(&out.stderr));
}

#[cfg(unix)]
#[test]
fn hardware_json_prints_a_report_from_the_ffmpeg_in_the_settings() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("folder");
    let ffmpeg = dir.path().join("ffmpeg");
    std::fs::write(&ffmpeg, "#!/bin/sh\nif [ \"$2\" = \"-encoders\" ]; then echo ' V....D libx264 x'; fi\nexit 0\n")
        .expect("stand-in");
    std::fs::set_permissions(&ffmpeg, std::fs::Permissions::from_mode(0o755)).expect("executable");
    let out = program(dir.path()).args(["hardware", "--json", "--ffmpeg"]).arg(&ffmpeg).output().expect("runs");
    // 1: no hardware encoder works with only a software one.
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    assert!(report["encoders"].is_array(), "{report}");
}

#[test]
fn logs_zip_of_an_empty_folder_writes_a_bundle() {
    let dir = tempfile::tempdir().expect("folder");
    let zip = dir.path().join("help.zip");
    let out = in_data(dir.path()).args(["logs", "zip", "-o"]).arg(&zip).output().expect("the program runs");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(std::fs::metadata(&zip).expect("the bundle").len() > 0);
}

#[test]
fn logs_sanitize_copies_a_text_log() {
    let dir = tempfile::tempdir().expect("folder");
    let log = dir.path().join("one.log");
    std::fs::write(&log, "started at /home/zed/media from 198.51.100.4\n").expect("log");
    let copy = dir.path().join("copy.log");
    let out = in_data(dir.path()).args(["logs", "sanitize", "-o"]).arg(&copy).arg(&log).output().expect("runs");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let cleaned = std::fs::read_to_string(&copy).expect("copy");
    assert!(!cleaned.contains("198.51.100.4"), "{cleaned}");
}

#[test]
fn help_lists_the_new_commands() {
    let shown = text(&run(&["help"]).stdout);
    for word in ["doctor", "hardware", "logs"] {
        assert!(shown.contains(word), "lacks {word}:\n{shown}");
    }
}

#[test]
fn the_service_flag_is_only_for_the_service_manager() {
    // Not first: refused everywhere, as the installer always puts it first.
    let out = run(&["--listen", "127.0.0.1:0", "--windows-service"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("--windows-service comes first"), "{}", text(&out.stderr));
    // First, outside the service manager: Windows says it wasn't started as a service, and nothing else runs.
    let out = run(&["--windows-service"]);
    if cfg!(windows) {
        assert_eq!(out.status.code(), Some(1));
        assert!(text(&out.stderr).contains("(os error 1063)"), "{}", text(&out.stderr));
    } else {
        assert_eq!(out.status.code(), Some(2));
    }
    assert!(!text(&out.stdout).contains("Listening"));
}

#[test]
fn the_service_flag_is_not_in_help() {
    assert!(!text(&run(&["--help"]).stdout).contains("windows-service"));
}

/// A server that is not there: the port was free a moment ago, and nothing took it. Never the usual port.
fn free_address() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    let address = listener.local_addr().expect("its address").to_string();
    drop(listener);
    address
}

#[test]
fn health_says_one_when_nothing_answers() {
    let address = free_address();
    let out = run(&["health", "--listen", &address]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("not answering"), "{}", text(&out.stderr));
}

#[test]
fn health_says_zero_for_a_server_that_answers_and_one_for_a_server_that_does_not() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    let address = listener.local_addr().expect("its address").to_string();
    let seen = std::thread::spawn(move || {
        let mut paths = Vec::new();
        for status in [200, 503] {
            let (mut stream, _) = listener.accept().expect("a caller");
            let mut buf = [0u8; 1024];
            let n = stream.read(&mut buf).unwrap_or(0);
            paths.push(text(&buf[..n]).lines().next().unwrap_or("").to_owned());
            let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}");
        }
        paths
    });
    assert_eq!(run(&["health", "--listen", &address]).status.code(), Some(0));
    let failing = run(&["health", "--listen", &address]);
    assert_eq!(failing.status.code(), Some(1));
    assert!(text(&failing.stderr).contains("503"), "{}", text(&failing.stderr));
    let paths = seen.join().expect("the stand-in server ends");
    assert!(paths.iter().all(|p| p.starts_with("GET /api/v2/health")), "{paths:?}");
}

#[test]
fn health_reads_the_address_from_the_variable_too() {
    let address = free_address();
    let dir = tempfile::tempdir().expect("folder");
    let out = program(dir.path()).env("WITTY_LISTEN", &address).arg("health").output().expect("the program runs");
    assert_eq!(out.status.code(), Some(1), "it asked the address from the variable, which nobody answers");
    assert!(text(&out.stderr).contains("not answering"), "{}", text(&out.stderr));
}

/// Asks a program this test started to stop, as a person at its terminal or the system would.
fn ask_to_stop(pid: u32) {
    let pid = pid.to_string();
    #[cfg(unix)]
    let out = Command::new("kill").args(["-TERM", &pid]).output();
    // Ctrl+Break is the one key press that Windows sends to a chosen group of programs.
    #[cfg(windows)]
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(
            "$k = Add-Type -PassThru -Name Keys -Namespace WittyTest -MemberDefinition \
             '[DllImport(\"kernel32.dll\", SetLastError=true)] public static extern bool GenerateConsoleCtrlEvent(uint e, uint g);'; \
             if (-not $k::GenerateConsoleCtrlEvent(1, [uint32]$env:WITTY_TEST_PID)) { exit 3 }",
        )
        .env("WITTY_TEST_PID", &pid)
        .output();
    let out = out.expect("asked");
    assert!(out.status.success(), "{:?}: {}", out.status, text(&out.stderr));
}

#[test]
fn a_server_that_is_told_to_stop_ends_cleanly_and_remembers_why() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().expect("folder");
    let address = free_address();
    let mut command = in_data(dir.path());
    command.args(["--listen", &address]).stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NEW_PROCESS_GROUP: the key press reaches this program, and not the test.
        command.creation_flags(0x200);
    }
    let mut server = command.spawn().expect("the server starts");
    let until = Instant::now() + Duration::from_secs(60);
    while run(&["health", "--listen", &address]).status.code() != Some(0) {
        assert!(Instant::now() < until && server.try_wait().expect("its state").is_none(), "it never answered");
        std::thread::sleep(Duration::from_millis(200));
    }
    ask_to_stop(server.id());
    let until = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = server.try_wait().expect("its state") {
            break status;
        }
        if Instant::now() > until {
            let _ = server.kill();
            panic!("it did not stop");
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(status.success(), "{status:?}");
    let last =
        std::fs::read_to_string(dir.path().join("data").join("run").join("last-run.json")).expect("the last run");
    // In a container, whoever sends SIGTERM is taken for the container's own stop.
    let whys = if cfg!(windows) { ["Ctrl+Break"; 2] } else { ["SIGTERM", "the container was stopped"] };
    assert!(whys.iter().any(|why| last.contains(why)), "{last}");
}

/// A port nothing answers on just now, and never the server's usual one.
fn free_port() -> String {
    loop {
        let port = std::net::TcpListener::bind("[::]:0").expect("a port").local_addr().expect("address").port();
        if port > 20000 {
            return port.to_string();
        }
    }
}

#[test]
fn config_port_in_data_writes_the_data_folders_file_and_nothing_else() {
    let dir = tempfile::tempdir().expect("folder");
    let dir = dir.path();
    let data = dir.join("service");
    // The installing account's own file, which must neither be read (it's broken) nor written.
    let mine = program(dir).args(["config", "init"]).output().expect("runs");
    assert!(mine.status.success(), "{}", text(&mine.stderr));
    let shown = program(dir).args(["config", "path"]).output().expect("runs");
    let shown = text(&shown.stdout);
    let own = shown.lines().find_map(|l| l.strip_prefix("Config file: ")).expect("its file").to_owned();
    std::fs::write(&own, "listen = \"nonsense\"\n").expect("write");
    std::fs::create_dir(&data).expect("folder");
    std::fs::write(data.join("config.toml"), "# kept\nlog-level = \"debug\"\n").expect("write");
    let port = free_port();
    let out =
        program(dir).args(["--data"]).arg(&data).args(["config", "port", "--in-data", &port]).output().expect("runs");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        std::fs::read_to_string(data.join("config.toml")).expect("read"),
        format!("listen = \"[::]:{port}\"\n# kept\nlog-level = \"debug\"\n")
    );
    assert_eq!(std::fs::read_to_string(&own).expect("read"), "listen = \"nonsense\"\n");
    assert_eq!(std::fs::read_dir(&data).expect("folder").count(), 1);
}

#[test]
fn config_port_in_data_refuses_a_bad_port_and_needs_a_folder() {
    let dir = tempfile::tempdir().expect("folder");
    let data = dir.path().join("service");
    for port in ["0", "25", "70000", "lots"] {
        let out = program(dir.path())
            .arg("--data")
            .arg(&data)
            .args(["config", "port", "--in-data", port])
            .output()
            .expect("runs");
        assert!(!out.status.success(), "{port}");
    }
    assert!(!data.exists());
    let out = program(dir.path()).args(["config", "port", "--in-data", "8096"]).output().expect("runs");
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("--data"), "{}", text(&out.stderr));
}

#[cfg(unix)]
#[test]
fn config_port_in_data_refuses_a_link() {
    let dir = tempfile::tempdir().expect("folder");
    let data = dir.path().join("service");
    std::fs::create_dir(&data).expect("folder");
    let outside = dir.path().join("outside");
    std::fs::write(&outside, "# not ours\n").expect("write");
    std::os::unix::fs::symlink(&outside, data.join("config.toml")).expect("link");
    let out = program(dir.path())
        .arg("--data")
        .arg(&data)
        .args(["config", "port", "--in-data", &free_port()])
        .output()
        .expect("runs");
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("link"), "{}", text(&out.stderr));
    assert_eq!(std::fs::read_to_string(&outside).expect("read"), "# not ours\n");
}

/// Every command says how to use it, however it is asked.
#[test]
fn every_command_explains_itself() {
    for (args, word) in [
        (&["doctor", "--help"][..], "--fix"),
        (&["doctor", "-h"], "--fix"),
        (&["logs", "--help"], "sanitize"),
        (&["logs", "-h"], "sanitize"),
        (&["logs", "help"], "sanitize"),
        (&["reset-password", "--help"], "--generate"),
        (&["reset-password", "-h"], "--generate"),
        (&["setup", "-h"], "--post-update"),
        (&["config", "init", "--help"], "--portable"),
    ] {
        let out = run(args);
        assert!(out.status.success(), "{args:?}: {}", text(&out.stderr));
        assert!(text(&out.stdout).contains(word), "{args:?} lacks {word}:\n{}", text(&out.stdout));
    }
}

#[test]
fn the_options_of_every_start_work_after_a_command() {
    let dir = tempfile::tempdir().expect("folder");
    let (data, logs, file) = (dir.path().join("data"), dir.path().join("logs"), dir.path().join("mine.toml"));
    std::fs::write(&file, "log-level = \"warn\"\n").expect("write");
    let after = |command: &[&str]| {
        let out = program(dir.path())
            .args(command)
            .arg("--config")
            .arg(&file)
            .arg("--data")
            .arg(&data)
            .arg("--log-dir")
            .arg(&logs)
            .args(["--listen", "127.0.0.1:9123", "--log", "debug"])
            .output()
            .expect("the program runs");
        assert!(out.status.success(), "{command:?}: {}", text(&out.stderr));
        text(&out.stdout)
    };
    let shown = after(&["config", "path"]);
    for expected in [file.display().to_string(), data.display().to_string(), logs.display().to_string()] {
        assert!(shown.contains(&expected), "lacks {expected}:\n{shown}");
    }
    assert!(shown.contains("9123"), "{shown}");
    assert!(after(&["config", "port"]).starts_with("9123"));
    after(&["backup", "list"]);
    // The config file can be named by the variable instead.
    let out = program(dir.path())
        .args(["config", "path"])
        .env("WITTY_CONFIG", &file)
        .env("WITTY_DATA_DIR", &data)
        .output()
        .expect("the program runs");
    assert!(text(&out.stdout).contains(&file.display().to_string()), "{}", text(&out.stdout));
    // And doctor takes the file and the folder too.
    std::fs::create_dir_all(&data).expect("data folder");
    let out = program(dir.path())
        .args(["doctor", "--json", "--config"])
        .arg(&file)
        .arg("--data")
        .arg(&data)
        .output()
        .expect("the program runs");
    assert!(text(&out.stdout).trim_start().starts_with('{'), "{}{}", text(&out.stdout), text(&out.stderr));
}

#[test]
fn a_backup_is_made_looked_into_and_restored_from_the_command_line() {
    use std::io::Write as _;
    let dir = tempfile::tempdir().expect("folder");
    // A server makes the whole database, as on any install; then it stops.
    let address = free_address();
    let mut server = in_data(dir.path())
        .args(["--listen", &address])
        .stdin(std::process::Stdio::null())
        .spawn()
        .expect("the server starts");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while run(&["health", "--listen", &address]).status.code() != Some(0) {
        assert!(std::time::Instant::now() < until, "it never answered");
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    server.kill().expect("our own server is ended");
    server.wait().expect("its end");
    let secret = "a long enough test password";
    let password_file = dir.path().join("password.txt");
    std::fs::write(&password_file, format!("{secret}\n")).expect("write");
    let kept = dir.path().join("kept.zip");
    let ok = |out: Output| {
        assert!(out.status.success(), "{}{}", text(&out.stdout), text(&out.stderr));
        text(&out.stdout)
    };

    let made = ok(in_data(dir.path())
        .args(["backup", "create", "--parts", "settings", "--password-file"])
        .arg(&password_file)
        .arg("-o")
        .arg(&kept)
        .output()
        .expect("runs"));
    assert!(made.contains("protected with your password") && kept.is_file(), "{made}");

    // The password on standard input, and in the variable.
    let mut inspect = in_data(dir.path())
        .args(["backup", "inspect", "--password-stdin"])
        .arg(&kept)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("runs");
    writeln!(inspect.stdin.take().expect("input"), "{secret}").expect("write");
    let seen = ok(inspect.wait_with_output().expect("runs"));
    assert!(seen.contains("password protected") && seen.contains("Settings"), "{seen}");
    ok(in_data(dir.path())
        .args(["backup", "inspect"])
        .arg(&kept)
        .env("WITTY_BACKUP_PASSWORD", secret)
        .output()
        .expect("runs"));

    let refused = in_data(dir.path()).args(["backup", "create", "--password", secret]).output().expect("runs");
    assert_eq!(refused.status.code(), Some(2));
    assert!(text(&refused.stderr).contains("command line"), "{}", text(&refused.stderr));

    let restored = ok(in_data(dir.path())
        .args(["backup", "restore", "--yes", "--password-file"])
        .arg(&password_file)
        .arg(&kept)
        .output()
        .expect("runs"));
    assert!(restored.contains("Restored."), "{restored}");
}

/// A password typed at the terminal, twice when a backup is made. `script` gives the program a terminal.
#[cfg(target_os = "linux")]
#[test]
fn a_backups_password_can_be_typed() {
    use std::io::Write as _;
    if std::process::Command::new("script").arg("--version").output().is_err() {
        eprintln!("skipped: this computer has no `script`");
        return;
    }
    let dir = tempfile::tempdir().expect("folder");
    let made = in_data(dir.path());
    drop(wms_db::Db::open(&dir.path().join("data")).expect("a database"));
    let kept = dir.path().join("kept.zip");
    let run = format!(
        "'{}' backup create --parts settings --ask-password -o '{}'",
        made.get_program().display(),
        kept.display()
    );
    let typed = |second: &str| {
        let mut terminal = std::process::Command::new("script");
        for (name, value) in made.get_envs() {
            match value {
                Some(value) => terminal.env(name, value),
                None => terminal.env_remove(name),
            };
        }
        let mut terminal = terminal
            .args(["-qec", &run, "/dev/null"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("script runs");
        let mut keys = terminal.stdin.take().expect("input");
        for line in ["a long enough test password", second] {
            std::thread::sleep(std::time::Duration::from_secs(1));
            writeln!(keys, "{line}").expect("typed");
        }
        let out = terminal.wait_with_output().expect("ends");
        drop(keys);
        (out.status.success(), text(&out.stdout))
    };
    let (made, said) = typed("another password altogether");
    assert!(!made && said.contains("aren't the same") && !kept.exists(), "{said}");
    let (made, said) = typed("a long enough test password");
    assert!(made && kept.is_file(), "{said}");
    assert!(!said.contains("test password"), "what is typed isn't shown: {said}");
}

/// A conversion ends with the server on Linux (LIB2-114): the parent of a started program is killed, and the program
/// goes with it.
#[cfg(target_os = "linux")]
#[test]
fn a_child_program_ends_when_its_parent_is_killed() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    // The shell stands for the server: it starts the program the way the server does, through the program's own shim.
    let script =
        format!("{} --wms-exec-child $$ 0 /bin/sleep 300 & echo $!; wait", env!("CARGO_BIN_EXE_wittymediaserver"));
    let mut parent = Command::new("/bin/sh")
        .args(["-c", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the stand-in server starts");
    let mut line = String::new();
    BufReader::new(parent.stdout.take().expect("its output")).read_line(&mut line).expect("the pid");
    let child: u32 = line.trim().parse().expect("a pid");
    let alive = |pid: u32| std::path::Path::new(&format!("/proc/{pid}")).exists();
    // It has to be running first, as the program and not the shim.
    let started = std::time::Instant::now();
    while std::fs::read_to_string(format!("/proc/{child}/comm")).map_or(true, |c| c.trim() != "sleep") {
        assert!(started.elapsed().as_secs() < 10, "the program never started");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    parent.kill().expect("the parent is killed");
    let _ = parent.wait();
    let started = std::time::Instant::now();
    while alive(child) && started.elapsed().as_secs() < 10 {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    if alive(child) {
        // Not left behind, whatever the failure.
        let _ = Command::new("/bin/kill").arg("-9").arg(child.to_string()).status();
    }
    assert!(!alive(child), "the program went on after its parent was killed");
}

#[test]
fn titles_are_put_right_by_hand_from_a_terminal() {
    let dir = tempfile::tempdir().expect("folder");
    let data = dir.path().join("data");
    let metadata = |args: &[&str]| {
        let out = program(dir.path()).arg("metadata").args(args).arg("--data").arg(&data).output().expect("it runs");
        (out.status.code(), text(&out.stdout), text(&out.stderr))
    };
    // Checking needs no database; the rest says so when there is none.
    let (code, said, _) = metadata(&["check"]);
    assert!(code == Some(0) && said.contains("no files in it yet"), "{said}");
    let (code, _, why) = metadata(&["export"]);
    assert!(code == Some(1) && why.contains("There's no database"), "{why}");
    assert!(!data.join("server.db").exists(), "asking makes nothing");

    // A library with one film, as a scan leaves it.
    let db = wms_db::Db::open(&data).expect("a database");
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    // Opened only for the look: the command needs the data folder to itself.
    let title = || {
        let db = wms_db::Db::open(&data).expect("the database");
        let read = db.read(|c| {
            c.query_row("SELECT title || '/' || coalesce(tagline, '') FROM items", [], |r| r.get::<_, String>(0))
                .map_err(wms_db::Error::from)
        });
        runtime.block_on(read).expect("a title")
    };
    runtime.block_on(async {
        db.area(wms_library::area()).await.expect("the library's tables");
        db.write(|tx| {
            tx.execute_batch(
                "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0);
                 INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at)
                   VALUES (1, 1, 'movie', 'one', 'Paper Lantern', 'paper lantern', 0, 0);
                 INSERT INTO media_files (item_id, part, path, size, modified)
                   VALUES (1, 0, '/films/Paper Lantern.mkv', 1, 1);",
            )
            .map_err(wms_db::Error::from)
        })
        .await
        .expect("a film");
    });
    drop(db);

    let (code, said, why) = metadata(&["export"]);
    assert!(code == Some(0) && said.contains("1 title: 1 written"), "{said}{why}");
    let file = find(&data.join("metadata"), "json").expect("the film's file");
    let written = std::fs::read_to_string(&file).expect("reads");
    let mut film: serde_json::Value = serde_json::from_str(&written).expect("JSON");
    film["tagline"] = "Lit by hand".into();
    std::fs::write(&file, serde_json::to_string_pretty(&film).expect("JSON")).expect("writes");

    let (code, said, _) = metadata(&["apply"]);
    assert!(code == Some(0) && said.contains("Lit by hand") && said.contains("Nothing has yet"), "{said}");
    assert_eq!(title(), "Paper Lantern/");
    let (code, said, why) = metadata(&["apply", "--apply"]);
    assert!(code == Some(0) && said.contains("1 title changed, 0 files left out."), "{said}{why}");
    assert_eq!(title(), "Paper Lantern/Lit by hand");
    let batch = said.split("metadata undo ").nth(1).expect("how to undo").trim().to_owned();
    let (code, said, why) = metadata(&["undo", &batch]);
    assert!(code == Some(0) && said.contains("1 title back as before"), "{said}{why}");
    assert_eq!(title(), "Paper Lantern/");

    std::fs::write(&file, "{ \"title\": ").expect("writes");
    let (code, said, _) = metadata(&["check"]);
    assert!(code == Some(1) && said.contains("problem: ") && said.contains("something to fix"), "{said}");
}

/// The first file with this ending under a folder.
fn find(folder: &std::path::Path, ending: &str) -> Option<std::path::PathBuf> {
    std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path()).find_map(|path| {
        if path.is_dir() {
            return find(&path, ending);
        }
        let hidden = path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
        (!hidden && path.extension().is_some_and(|e| e == ending)).then_some(path)
    })
}

#[test]
fn an_account_command_makes_no_database_in_a_mistyped_folder() {
    for args in [["reset-2fa", "somebody"], ["reset-password", "somebody"]] {
        let dir = tempfile::tempdir().expect("folder");
        let out = in_data(dir.path()).args(args).output().expect("the program runs");
        assert!(!out.status.success(), "{args:?}");
        assert!(text(&out.stderr).contains("no server database"), "{args:?}: {}", text(&out.stderr));
        assert_eq!(std::fs::read_dir(dir.path().join("data")).expect("data folder").count(), 0, "{args:?}");
    }
}
