// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use super::*;

struct Place {
    dir: tempfile::TempDir,
    env: Environment,
}

impl Place {
    fn new() -> Place {
        let dir = tempfile::tempdir().expect("folder");
        let mut env = Environment::empty(dir.path().join("program"));
        env.home = Some(dir.path().join("home"));
        // Windows keeps its folders in variables, not under the home folder alone.
        env.vars.insert("APPDATA".into(), dir.path().join("home/AppData/Roaming").into());
        env.vars.insert("LOCALAPPDATA".into(), dir.path().join("home/AppData/Local").into());
        env.cwd = dir.path().join("cwd");
        env.vars.insert("WITTY_POINTER_FILE".into(), dir.path().join("pointer.toml").into());
        Place { dir, env }
    }
    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }
    fn file(&self, text: &str) -> PathBuf {
        let path = self.dir.path().join("conf/config.toml");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        std::fs::write(&path, text).expect("write");
        path
    }
    fn options(&self) -> Options {
        Options { data_dir: Some(self.data()), ..Options::default() }
    }
    fn load(&self, options: Options) -> Result<Config, Error> {
        Config::load_in(options, &self.env)
    }
    /// Loads with the file `text`, and the options that `change` makes.
    fn with(&self, text: &str, change: impl FnOnce(&mut Options)) -> Result<Config, Error> {
        let mut options = Options { config: Some(self.file(text)), ..self.options() };
        change(&mut options);
        self.load(options)
    }
}

#[test]
fn defaults_need_no_file() {
    let p = Place::new();
    let c = p.load(p.options()).expect("config");
    assert_eq!(c.listen.port(), 9797);
    assert_eq!(c.set_by, SetBy::Default);
    assert_eq!(c.log_dir, p.data().join("logs"));
    assert_eq!(c.cache_dir, p.data().join("cache"));
    assert_eq!(c.metadata_dir, p.data().join("cache/images"));
    assert_eq!(c.transcode_dir, p.data().join("transcode"));
    assert_eq!((c.log_level.as_str(), c.max_transcodes, c.max_connections, c.p2p_port), ("info", 0, 2048, 0));
    assert!(c.open_browser && !c.remote_access && !c.setup_from_home && !c.allow_network_paths && !c.dev);
    assert!(!c.gaming_custom_cores && !c.only_official_modules && !c.watch_stdin && !c.portable && !c.file_exists);
    assert_eq!((c.ffmpeg, c.public_url, c.stem_separator, c.memory_limit, c.machine), (None, None, None, None, None));
    assert_eq!(c.file, p.data().join("config.toml"));
    assert_eq!(c.data_from, DataFrom::Flag);
}

/// A flag beats the file, and the file beats the default, for every key that has a value.
#[test]
fn flag_beats_file_beats_default() {
    let p = Place::new();
    let all = r#"
listen = "127.0.0.1:1111"
cache-dir = "fc"
metadata-dir = "fm"
transcode-dir = "ft"
log-dir = "fl"
log-level = "debug"
ffmpeg = "bin/ffmpeg"
ffprobe = "ffprobe"
max-transcodes = 7
max-connections = 100
p2p-port = 2000
memory-limit = "1G"
public-url = "https://file.example/"
remote-access = true
setup-from-home = true
allow-network-paths = true
gaming-custom-cores = true
only-official-modules = true
stem-separator = "sep {input} {output}"
trusted-proxies = "10.0.0.1"
open-browser = false
"#;
    let c = p.with(all, |_| {}).expect("from the file");
    let conf = p.dir.path().join("conf");
    assert_eq!(c.listen.port(), 1111);
    assert_eq!(c.set_by, SetBy::File);
    assert_eq!((c.cache_dir.clone(), c.metadata_dir.clone()), (conf.join("fc"), conf.join("fm")));
    assert_eq!((c.transcode_dir.clone(), c.log_dir.clone()), (conf.join("ft"), conf.join("fl")));
    assert_eq!(c.log_level, "debug");
    // A program with a folder is from the file's folder; a bare name stays a name for the path.
    assert_eq!((c.ffmpeg.clone(), c.ffprobe.clone()), (Some(conf.join("bin/ffmpeg")), Some("ffprobe".into())));
    assert_eq!((c.max_transcodes, c.max_connections, c.p2p_port), (7, 100, 2000));
    assert_eq!(c.memory_limit, Some(1 << 30));
    assert_eq!(c.public_url.as_deref(), Some("https://file.example"));
    assert!(
        c.remote_access
            && c.setup_from_home
            && c.allow_network_paths
            && c.gaming_custom_cores
            && c.only_official_modules
            && !c.open_browser
    );
    assert_eq!(c.stem_separator.as_deref(), Some("sep {input} {output}"));
    assert_eq!(c.trusted_proxies.len(), 1);

    let c = p
        .with(all, |o| {
            o.listen = Some("127.0.0.1:2222".into());
            o.cache_dir = Some("rc".into());
            o.metadata_dir = Some(p.dir.path().join("abs/rm"));
            o.transcode_dir = Some("rt".into());
            o.log_dir = Some("rl".into());
            o.log_level = Some("warn".into());
            o.ffmpeg = Some("/x/ffmpeg".into());
            o.ffprobe = Some("/x/ffprobe".into());
            o.max_transcodes = Some(2);
            o.max_connections = Some(16);
            o.p2p_port = Some(0);
            o.memory_limit = Some("512M".into());
            o.public_url = Some("http://flag.example".into());
            o.remote_access = Some(false);
            o.setup_from_home = Some(false);
            o.allow_network_paths = Some(false);
            o.gaming_custom_cores = Some(false);
            o.stem_separator = Some("other".into());
            o.trusted_proxies = Some("10.0.0.2,10.0.0.3".into());
            o.open_browser = Some(true);
        })
        .expect("from the flags");
    let cwd = &p.env.cwd;
    assert_eq!((c.listen.port(), c.set_by), (2222, SetBy::Command));
    assert_eq!((c.cache_dir.clone(), c.metadata_dir.clone()), (cwd.join("rc"), p.dir.path().join("abs/rm")));
    assert_eq!((c.transcode_dir.clone(), c.log_dir.clone()), (cwd.join("rt"), cwd.join("rl")));
    assert_eq!(c.log_level, "warn");
    assert_eq!((c.ffmpeg.clone(), c.ffprobe.clone()), (Some("/x/ffmpeg".into()), Some("/x/ffprobe".into())));
    assert_eq!((c.max_transcodes, c.max_connections, c.p2p_port), (2, 16, 0));
    assert_eq!(c.memory_limit, Some(512 << 20));
    assert_eq!(c.public_url.as_deref(), Some("http://flag.example"));
    assert!(
        !c.remote_access && !c.setup_from_home && !c.allow_network_paths && !c.gaming_custom_cores && c.open_browser
    );
    assert_eq!(c.stem_separator.as_deref(), Some("other"));
    assert_eq!(c.trusted_proxies.len(), 2);
}

#[test]
fn the_data_folder_is_chosen_in_order() {
    let p = Place::new();
    // A flag or a variable first; from where the server started when it is not a full path.
    let c = p.load(Options { data_dir: Some("rel".into()), ..Options::default() }).expect("config");
    assert_eq!((c.data_dir, c.data_from), (p.env.cwd.join("rel"), DataFrom::Flag));
    let from_env = p.dir.path().join("from/env");
    let env = p.env.clone().with("WITTY_DATA_DIR", &from_env.to_string_lossy());
    let c = Config::load_in(Options { data_dir: Some(from_env.clone()), ..Options::default() }, &env).expect("config");
    assert_eq!((c.data_dir, c.data_from), (from_env, DataFrom::Env));
    // Then the file, from the file's folder.
    let c = p.with("data-dir = \"mine\"", |o| o.data_dir = None).expect("config");
    assert_eq!((c.data_dir, c.data_from), (p.dir.path().join("conf/mine"), DataFrom::Config));
    // Then portable: beside the file.
    let c = p.with("portable = true", |o| o.data_dir = None).expect("config");
    assert_eq!((c.data_dir, c.data_from, c.portable), (p.dir.path().join("conf/data"), DataFrom::Portable, true));
    // Then the usual place.
    let c = p.load(Options::default()).expect("config");
    assert_eq!(c.data_from, DataFrom::Default);
    // A config file beside the program makes it portable.
    std::fs::create_dir_all(p.dir.path().join("program")).expect("folder");
    std::fs::write(p.dir.path().join("program").join(FILE_NAME), "").expect("write");
    let c = p.load(Options::default()).expect("config");
    assert_eq!((c.data_dir, c.portable), (p.dir.path().join("program/data"), true));
}

#[test]
fn the_search_order_picks_the_first_file() {
    let p = Place::new();
    let user = user_config_file(&p.env).expect("a user file");
    std::fs::create_dir_all(user.parent().expect("parent")).expect("folder");
    std::fs::write(&user, "log-level = \"warn\"").expect("write");
    let c = p.load(p.options()).expect("config");
    assert_eq!((c.log_level.as_str(), c.file.clone(), c.portable), ("warn", user.clone(), false));
    // Beside the program outranks the user's; an explicit file outranks both.
    std::fs::create_dir_all(p.dir.path().join("program")).expect("folder");
    std::fs::write(p.dir.path().join("program").join(FILE_NAME), "log-level = \"error\"").expect("write");
    let c = p.load(p.options()).expect("config");
    assert_eq!((c.log_level.as_str(), c.portable), ("error", true));
    let c = p.with("log-level = \"debug\"", |_| {}).expect("config");
    assert_eq!(c.log_level, "debug");
}

#[test]
fn the_data_folders_file_is_the_last_resort() {
    let p = Place::new();
    std::fs::create_dir_all(p.data()).expect("folder");
    std::fs::write(p.data().join(FILE_NAME), "listen = \"127.0.0.1:5\"\nlog-dir = \"l\"").expect("write");
    let c = p.load(p.options()).expect("config");
    assert_eq!((c.listen.port(), c.set_by, c.file_exists), (5, SetBy::File, true));
    assert_eq!(c.log_dir, p.data().join("l"));
    std::fs::write(p.data().join(FILE_NAME), "portable = true").expect("write");
    assert!(matches!(p.load(p.options()), Err(Error::DataNamedInData { .. })));
}

#[test]
fn a_typo_is_refused_naming_the_file() {
    let p = Place::new();
    let error = p.with("lisen = \"127.0.0.1:1\"", |_| {}).expect_err("a typo").to_string();
    assert!(error.contains("lisen") && error.contains("config.toml"), "{error}");
    let error = p.with("max-transcodes = \"many\"", |_| {}).expect_err("a type").to_string();
    assert!(error.contains("config.toml"), "{error}");
}

#[test]
fn a_file_that_was_asked_for_has_to_exist() {
    let p = Place::new();
    let missing = Options { config: Some(p.dir.path().join("no.toml")), ..p.options() };
    assert!(matches!(p.load(missing), Err(Error::Read { .. })));
}

#[test]
fn bad_values_are_refused_in_words() {
    let p = Place::new();
    let refused = |text: &str, change: fn(&mut Options)| p.with(text, change).expect_err("refused").to_string();
    assert!(refused("", |o| o.max_transcodes = Some(0)).contains("max-transcodes must be at least 1"));
    assert!(refused("max-transcodes = -3", |_| {}).contains("max-transcodes"));
    assert!(refused("", |o| o.max_connections = Some(15)).contains("at least 16"));
    assert!(refused("p2p-port = 80", |_| {}).contains("p2p-port"));
    assert!(refused("p2p-port = 70000", |_| {}).contains("p2p-port"));
    assert!(refused("listen = \"nonsense\"", |_| {}).contains("nonsense"));
    assert!(refused("", |o| o.listen = Some(String::new())).contains("--listen needs"));
    assert!(refused("public-url = \"example.com\"", |_| {}).contains("public-url"));
    assert!(refused("trusted-proxies = \"nginx\"", |_| {}).contains("trusted-proxies"));
    assert!(refused("memory-limit = \"lots\"", |_| {}).contains("memory-limit"));
    // The edges that are fine.
    assert_eq!(p.with("", |o| o.p2p_port = Some(1024)).expect("ok").p2p_port, 1024);
    assert_eq!(p.with("", |o| o.p2p_port = Some(65535)).expect("ok").p2p_port, 65535);
}

#[test]
fn an_address_may_be_just_a_port() {
    let p = Place::new();
    let c = p.with("", |o| o.listen = Some(":8100".into())).expect("config");
    assert_eq!(c.listen, "[::]:8100".parse().expect("address"));
    // An empty variable is no variable.
    let env = p.env.clone().with("WITTY_LISTEN", "");
    let c = Config::load_in(Options { listen: Some(String::new()), ..p.options() }, &env).expect("config");
    assert_eq!((c.listen.port(), c.set_by), (9797, SetBy::Default));
}

#[test]
fn empty_values_mean_the_default() {
    let p = Place::new();
    let c = p
        .with("ffmpeg = \"\"\ncache-dir = \"\"\npublic-url = \"\"\nlog-level = \"\"\nlisten = \"\"", |_| {})
        .expect("config");
    assert_eq!((c.ffmpeg, c.public_url, c.log_level.as_str()), (None, None, "info"));
    assert_eq!((c.cache_dir, c.set_by), (p.data().join("cache"), SetBy::Default));
}

#[test]
fn sizes_are_read() {
    assert_eq!(parse_size("512M").expect("size"), Some(512 << 20));
    assert_eq!(parse_size("1.5g").expect("size"), Some(3 << 29));
    assert_eq!(parse_size("2GiB").expect("size"), Some(2 << 30));
    assert_eq!(parse_size("4096").expect("size"), Some(4096));
    assert_eq!(parse_size("0").expect("size"), None);
    assert!(parse_size("-1G").is_err() && parse_size("G").is_err());
    let p = Place::new();
    assert_eq!(p.with("memory-limit = 1048576", |_| {}).expect("config").memory_limit, Some(1 << 20));
}

#[test]
fn the_browser_opens_only_where_a_person_is() {
    let p = Place::new();
    let mut c = p.load(p.options()).expect("config");
    c.started.desktop = true;
    assert!(c.should_open_browser());
    for stop in [
        |c: &mut Config| c.open_browser = false,
        |c: &mut Config| c.started.no_dialog = true,
        |c: &mut Config| c.started.supervised = true,
        |c: &mut Config| c.started.docker = true,
        |c: &mut Config| c.watch_stdin = true,
        |c: &mut Config| c.started.desktop = false,
    ] {
        let mut other = c.clone();
        stop(&mut other);
        assert!(!other.should_open_browser());
    }
    // WITTY_NO_BROWSER turns it off, and the flag turns it back on.
    let env = p.env.clone().with("WITTY_NO_BROWSER", "1");
    assert!(!Config::load_in(p.options(), &env).expect("config").open_browser);
    let on = Options { open_browser: Some(true), ..p.options() };
    assert!(Config::load_in(on, &env).expect("config").open_browser);
    // A Windows service has no person at a screen, even with the flag.
    let service = Options { open_browser: Some(true), windows_service: true, ..p.options() };
    let c = Config::load_in(service, &p.env).expect("config");
    assert!(c.started.windows_service && c.started.supervised && !c.should_open_browser());
}

#[test]
fn machine_and_markers_are_read_from_the_variables() {
    let p = Place::new();
    let env = p
        .env
        .clone()
        .with("WITTY_MACHINE", "Large")
        .with("WITTY_SUPERVISED", "1")
        .with("WITTY_NO_DIALOG", "1")
        .with("WITTY_RESTARTED", "1")
        .with("WITTY_TRAY_RESTART", "1")
        .with("WITTY_DOCKER", "1");
    let c = Config::load_in(p.options(), &env).expect("config");
    assert_eq!(c.machine, Some(MachineClass::Roomy));
    let s = c.started;
    assert!(s.supervised && s.no_dialog && s.restarted && s.tray_restart && s.docker);
    let nonsense = p.env.clone().with("WITTY_MACHINE", "huge");
    assert_eq!(Config::load_in(p.options(), &nonsense).expect("config").machine, None);
}

/// The Go server's own variables, and the ones only its build scripts read, mean nothing to this server.
#[test]
fn variables_only_the_go_server_read_are_ignored() {
    let p = Place::new();
    let plain = p.load(p.options()).expect("config");
    let env = p
        .env
        .clone()
        .with("WMS_PPROF", "0.0.0.0:6060")
        .with("WITTY_PPROF", "0.0.0.0:6060")
        .with("GOGC", "1")
        .with("GOMEMLIMIT", "1B")
        .with("GOMAXPROCS", "1")
        .with("WMS_SIGNING_KEY", "not a key")
        .with("WMS_UPDATE_FEED", "http://feed.invalid/")
        .with("WMS_MODULE_FEED", "http://feed.invalid/")
        .with("WITTY_JAVA", "/not/java");
    let c = Config::load_in(p.options(), &env).expect("they stop nothing");
    assert_eq!((c.listen, c.memory_limit, c.dev), (plain.listen, None, false));
}

#[test]
fn folders_are_made_private() {
    let p = Place::new();
    let c = p.load(p.options()).expect("config");
    c.make_folders().expect("made");
    assert!(c.log_dir.is_dir() && c.metadata_dir.is_dir() && c.transcode_dir.is_dir());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&c.cache_dir).expect("meta").permissions().mode();
        assert_eq!(mode & 0o007, 0);
    }
}

#[test]
fn a_starter_file_is_valid_and_not_replaced() {
    let p = Place::new();
    let file = init(&p.env, false).expect("written");
    assert_eq!(Some(file.clone()), user_config_file(&p.env));
    // Uncommenting everything must still be a file the server reads.
    let all: String = starter(false)
        .lines()
        .map(|l| l.strip_prefix("# ").filter(|r| r.contains('=')).unwrap_or(l))
        .collect::<Vec<_>>()
        .join("\n");
    let loaded = p.with(&all, |_| {}).expect("every key in the starter is a real key");
    assert_eq!(loaded.max_transcodes, 4);
    assert!(matches!(init(&p.env, false), Err(Error::Exists(_))));
    let portable = init(&p.env, true).expect("written");
    assert_eq!(portable, p.dir.path().join("program").join(FILE_NAME));
    let c = p.load(Options::default()).expect("config");
    assert_eq!((c.portable, c.data_dir), (true, p.dir.path().join("program/data")));
}

#[test]
fn a_saved_port_keeps_the_rest_of_the_file() {
    let p = Place::new();
    std::fs::create_dir_all(p.data()).expect("folder");
    let file = p.data().join(FILE_NAME);
    std::fs::write(&file, "# mine\nlog-level = \"debug\"\nlisten = \"127.0.0.1:1\"\n").expect("write");
    let c = p.load(p.options()).expect("config");
    assert_eq!((c.set_by, c.file.clone()), (SetBy::File, file.clone()));
    save_port(&file, c.listen, 8100).expect("saved");
    let c = p.load(p.options()).expect("config");
    assert_eq!(c.listen, "127.0.0.1:8100".parse().expect("address"));
    assert_eq!(c.log_level, "debug");
    assert!(std::fs::read_to_string(&file).expect("read").starts_with("# mine\n"));

    let empty = Place::new();
    let c = empty.load(empty.options()).expect("config");
    assert_eq!(c.set_by, SetBy::Default);
    save_port(&c.file, c.listen, 8101).expect("saved");
    assert_eq!(empty.load(empty.options()).expect("config").listen.port(), 8101);
}

#[test]
fn folders_inside_the_data_folder_follow_a_move() {
    let dir = tempfile::tempdir().expect("temp");
    let (old, new, elsewhere) = (dir.path().join("old"), dir.path().join("new"), dir.path().join("elsewhere"));
    let options = Options { data_dir: Some(old), transcode_dir: Some(elsewhere.clone()), ..Options::default() };
    let mut config = Config::load_in(options, &Environment::empty(dir.path().join("program"))).expect("load");
    config.move_data_dir(&new);
    assert_eq!(config.data_dir, new);
    assert_eq!(config.log_dir, new.join("logs"));
    assert_eq!(config.transcode_dir, elsewhere);
}

/// docs/CONFIG.md lists every variable, flag and key of the file, and names none that don't exist.
#[test]
fn the_guide_lists_what_the_server_reads() {
    use std::collections::BTreeSet;

    let guide = include_str!("../../../docs/CONFIG.md");

    // Every WITTY_ name this crate's code holds in quotes.
    let sources = [
        include_str!("lib.rs"),
        include_str!("env.rs"),
        include_str!("location.rs"),
        include_str!("started.rs"),
        include_str!("port.rs"),
        include_str!("proxies.rs"),
        include_str!("init.rs"),
        include_str!("prompt.rs"),
    ];
    let known: BTreeSet<&str> =
        sources.iter().flat_map(|s| s.split('"').filter(|p| p.strip_prefix("WITTY_").is_some_and(is_name))).collect();
    let named: BTreeSet<&str> = guide
        .split(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
        .filter(|w| w.starts_with("WITTY_"))
        .collect();
    assert!(known.contains("WITTY_LISTEN") && known.contains("WITTY_MACHINE"), "{known:?}");
    let missing: Vec<_> = known.difference(&named).collect();
    let unknown: Vec<_> = named.difference(&known).collect();
    assert!(missing.is_empty() && unknown.is_empty(), "docs/CONFIG.md misses {missing:?} and invents {unknown:?}");

    // The file's keys, as its reader names them when it meets one it doesn't know.
    let refusal = toml::from_str::<File>("no-such-key = 1").expect_err("refused").to_string();
    let (_, expected) = refusal.split_once("expected one of").expect("the list of keys");
    let keys: BTreeSet<&str> = expected.split('`').skip(1).step_by(2).collect();
    assert!(keys.contains("listen") && keys.contains("memory-limit"), "{keys:?}");
    // A table row that starts with a lower-case word in code marks is a key.
    let rows: BTreeSet<&str> = guide
        .lines()
        .filter_map(|l| l.strip_prefix("| `")?.split_once("` |").map(|(cell, _)| cell))
        .filter(|cell| cell.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
        .collect();
    let missing: Vec<_> = keys.difference(&rows).collect();
    let unknown: Vec<_> = rows.difference(&keys).collect();
    assert!(missing.is_empty() && unknown.is_empty(), "docs/CONFIG.md misses {missing:?} and invents {unknown:?}");

    // Every flag.
    let command = <Options as clap::Args>::augment_args(clap::Command::new("x"));
    for flag in command.get_arguments().filter_map(clap::Arg::get_long) {
        let written = [format!("`--{flag}`"), format!("`--{flag}=false`")];
        assert!(written.iter().any(|w| guide.contains(w)), "docs/CONFIG.md misses --{flag}");
    }

    // The examples are files the server takes.
    for example in guide.split("```toml\n").skip(1) {
        let text = example.split("```").next().unwrap_or_default();
        toml::from_str::<File>(text).unwrap_or_else(|e| panic!("an example in docs/CONFIG.md: {e}\n{text}"));
    }
}

/// Capitals, digits and underscores, ending in one of the first two.
fn is_name(text: &str) -> bool {
    !text.is_empty()
        && !text.ends_with('_')
        && text.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

#[test]
fn a_folder_of_modules_is_named_in_the_file_or_on_the_command_line() {
    let p = Place::new();
    assert_eq!(p.load(p.options()).expect("config").local_module_store, None);
    let text = "local-module-store = \"shelf\"\nlocal-module-store-key = \"ed25519:abc\"\n";
    let c = p.with(text, |_| {}).expect("from the file");
    assert_eq!(c.local_module_store, Some(p.dir.path().join("conf/shelf")), "from the file's folder");
    assert_eq!(c.local_module_store_key.as_deref(), Some("ed25519:abc"));
    let flag = p.dir.path().join("other");
    let c = p.with(text, |o| o.local_module_store = Some(flag.clone())).expect("the flag wins");
    assert_eq!(c.local_module_store, Some(flag));
}
