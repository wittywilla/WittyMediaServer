// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Commands about accounts.

use std::io::{BufRead, Write};

use wms_core::{Db, Role};

use super::Error;

/// The most `--password-stdin` reads: far more than any password, and what's after it can't be one anyway.
const MOST_INPUT: u64 = 4096;

/// What `reset-password` is asked. The new password is never taken on the command line, where the system's list of
/// running programs and the shell's history could keep it.
#[derive(Debug, Clone, clap::Args)]
pub struct ResetPassword {
    /// Lists every account's name, in case that's forgotten too.
    #[arg(long, conflicts_with_all = ["generate", "password_stdin", "name"])]
    pub list: bool,
    /// Makes a random password of 20 characters and shows it once, instead of asking for one.
    #[arg(long, conflicts_with = "password_stdin")]
    pub generate: bool,
    /// Reads the new password from one line of input, for a script, instead of asking for it.
    #[arg(long)]
    pub password_stdin: bool,
    /// The name the account signs in with. A name that starts with a dash comes after `--`.
    #[arg(required_unless_present = "list")]
    pub name: Option<String>,
}

fn describe(role: Role, two_factor: bool) -> String {
    let what = match role {
        Role::Admin => "Administrator",
        Role::Adult => "Adult",
        Role::Kids => "Kids",
        Role::Guest => "Guest",
    };
    if two_factor { format!("{what}, two-factor on") } else { what.to_owned() }
}

/// Asks for the new password twice at the terminal without showing it, so that a slip of the finger can't lock
/// anyone out again.
fn ask_twice() -> Result<String, Error> {
    let first = rpassword::prompt_password("New password: ")?;
    let second = rpassword::prompt_password("The same again: ")?;
    if first != second {
        return Err(Error::Refused("Those two didn't match, so nothing was changed.".into()));
    }
    Ok(first)
}

/// `reset-password`: a new password for an account that can't sign in, or the list of accounts. It runs on the
/// server's own computer and writes to its files, so it only works for someone who could already do that. It signs the
/// account out everywhere and leaves its two-factor sign-in as it was.
pub async fn reset_password(
    db: Db,
    args: ResetPassword,
    input: &mut impl BufRead,
    out: &mut impl Write,
    ask: impl FnOnce() -> Result<String, Error>,
) -> Result<(), Error> {
    if args.list {
        let accounts = wms_core::recoverable_accounts(&db).await?;
        if accounts.is_empty() {
            writeln!(out, "This server has no accounts yet. First-time setup makes the first one.")?;
        }
        for a in accounts {
            // Quoted: a name can hold anything.
            writeln!(out, "{:<42} {}", format!("{:?}", a.name), describe(a.role, a.two_factor))?;
        }
        return Ok(());
    }
    let name = args.name.unwrap_or_default();
    let key = name.trim().to_lowercase();
    let accounts = wms_core::recoverable_accounts(&db).await?;
    let Some(account) = accounts.iter().find(|a| a.name.to_lowercase() == key) else {
        return Err(Error::NoAccount(name));
    };
    let password = if args.generate {
        wms_core::temporary_password()?
    } else if args.password_stdin {
        let mut line = String::new();
        let mut limited = std::io::Read::take(&mut *input, MOST_INPUT);
        limited.read_line(&mut line).ok();
        line.trim_end_matches(['\r', '\n']).to_owned()
    } else {
        // Whether the name is right is known before anyone types a password for it.
        let least = wms_core::minimum_password(account.role);
        eprintln!(
            "A new password for {:?} ({}). At least {least} characters.",
            account.name,
            describe(account.role, account.two_factor)
        );
        ask()?
    };
    let (account, weak) = wms_core::recover_password(&db, &name, password.clone()).await?;
    if args.generate {
        writeln!(
            out,
            "The new password for {:?}, shown only this once:\n\n    {password}\n\nSign in with it, then change it under Settings, Profiles.",
            account.name
        )?;
    } else {
        writeln!(out, "The password for {:?} is changed. It's signed out everywhere.", account.name)?;
        if weak {
            writeln!(
                out,
                "That password would be easy to guess, which matters if this server can be reached from the internet."
            )?;
        }
    }
    if account.two_factor {
        writeln!(
            out,
            "Two-factor sign-in is still on. If the phone and recovery codes are gone too: wittymediaserver reset-2fa {:?}",
            account.name
        )?;
    }
    writeln!(out, "If the server says there were too many wrong tries, wait for the time it gives, or restart it.")?;
    Ok(())
}

/// The file in the data folder that holds the setup code until the first account is made, for a server with no console
/// to read: a service, a container that restarted, a computer with no screen.
pub const SETUP_CODE_FILE: &str = "setup-code.txt";

/// Leaves the setup code where whoever is at the server can read it, and keeps it out of every log. Only the account
/// that can read the data folder can read the file, and that account could make itself the owner anyway.
pub fn keep_setup_code(folder: &std::path::Path, code: &str) -> std::io::Result<()> {
    wms_log::redact::keep_secret(code);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(folder.join(SETUP_CODE_FILE))?;
    writeln!(file, "{code}")
}

/// Takes the setup code file away, once the first account exists. A file that isn't there is as it should be.
pub fn forget_setup_code(folder: &std::path::Path) {
    match std::fs::remove_file(folder.join(SETUP_CODE_FILE)) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => tracing::warn!(%error, "the setup code file couldn't be removed"),
    }
}

/// Why a command that writes to the server's data can't run as this account, if it can't: it is root, and the files
/// belong to someone else. What root writes (the database's journal files) would belong to root, and the server,
/// which runs as that someone, couldn't open them.
#[cfg(any(unix, test))]
fn owner_refusal(root: bool, owner: Option<u32>, folder: &std::path::Path) -> Option<String> {
    let owner = owner.filter(|uid| root && *uid != 0)?;
    let folder = folder.display();
    Some(format!(
        "The server's files belong to the account with number {owner}, and this is running as root, which would stop the server opening them. Run it as that account, for example: sudo -u '#{owner}' wittymediaserver <command> --data {folder}"
    ))
}

/// Refuses to write to the data of a server that runs as another account, when this is root. Elsewhere there is
/// nothing to check: Windows has no such account that can write files others can't open.
pub fn data_owner_ok(folder: &std::path::Path) -> Result<(), Error> {
    #[cfg(unix)]
    {
        let root = rustix::process::getuid().is_root();
        let owner = rustix::fs::stat(folder.join(wms_db::FILE)).ok().map(|s| s.st_uid);
        if let Some(words) = owner_refusal(root, owner, folder) {
            return Err(Error::Refused(words));
        }
    }
    #[cfg(not(unix))]
    let _ = folder;
    Ok(())
}

/// `reset-password` on the terminal.
pub async fn reset_password_here(db: Db, args: ResetPassword) -> Result<(), Error> {
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut out = std::io::stdout();
    reset_password(db, args, &mut input, &mut out, ask_twice).await
}

/// `reset-2fa`: turns off an account's two-factor sign-in, and signs it out everywhere.
pub async fn reset_two_factor(db: Db, name: String) -> Result<(), Error> {
    let shown = name.clone();
    match db.write(move |tx| wms_core::reset_two_factor_by_name(tx, &name)).await {
        Err(wms_core::Error::NotFound) => return Err(Error::NoAccount(shown)),
        other => other?,
    }
    tracing::warn!(account = %shown, "two-factor sign-in was reset on the server's computer");
    println!("Two-factor sign-in is off for {shown}, and it's signed out everywhere.");
    Ok(())
}

/// `reset-2fa-rule`: nobody is asked for two-factor sign-in any more. A running server goes by it at once.
pub async fn reset_two_factor_rule(db: Db) -> Result<(), Error> {
    db.write(|tx| wms_core::lift_two_factor_rules(tx)).await?;
    tracing::warn!("the rules that ask for two-factor sign-in were lifted on the server's computer");
    println!("Nobody has to use two-factor sign-in any more. Accounts that have it on keep it.");
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    async fn server_with_accounts() -> (tempfile::TempDir, Db, wms_core::Core) {
        let folder = tempfile::tempdir().unwrap();
        let db = Db::open(folder.path()).unwrap();
        let core = wms_core::Core::new(db.clone()).await.unwrap();
        let origin = wms_core::Origin {
            address: "127.0.0.1".parse().unwrap(),
            here: true,
            home: true,
            secure: false,
            proxied: false,
        };
        let first = core.create_first_account("Ada", "old password!".into(), "d".into(), None, origin);
        let owner = first.await.unwrap();
        let viewer = core.viewer(&owner.token).await.unwrap().unwrap();
        core.create_account(&viewer, "-dash", Role::Kids, Some("1234".into()), None).await.unwrap();
        core.finish_first_run("0.10.0").await.unwrap();
        (folder, db, core)
    }

    fn args(name: Option<&str>, list: bool, generate: bool, stdin: bool) -> ResetPassword {
        ResetPassword { list, generate, password_stdin: stdin, name: name.map(Into::into) }
    }

    async fn run(db: &Db, args: ResetPassword, input: &str) -> (Result<(), Error>, String) {
        let mut out = Vec::new();
        let mut input = input.as_bytes();
        let done = reset_password(db.clone(), args, &mut input, &mut out, || Ok("typed password".into())).await;
        (done, String::from_utf8(out).unwrap())
    }

    #[test]
    fn root_may_not_write_to_the_files_of_another_account() {
        let folder = std::path::Path::new("/data");
        assert!(owner_refusal(true, Some(1000), folder).is_some_and(|w| w.contains("1000") && w.contains("/data")));
        assert!(owner_refusal(true, Some(0), folder).is_none(), "root's own");
        assert!(owner_refusal(false, Some(1000), folder).is_none(), "not root");
        assert!(owner_refusal(true, None, folder).is_none(), "no database to belong to anyone");
    }

    #[test]
    fn the_setup_code_is_kept_in_a_file_and_out_of_the_logs() {
        let folder = tempfile::tempdir().unwrap();
        keep_setup_code(folder.path(), "QWERT-YUIOP").unwrap();
        let text = std::fs::read_to_string(folder.path().join(SETUP_CODE_FILE)).unwrap();
        assert_eq!(text, "QWERT-YUIOP\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(folder.path().join(SETUP_CODE_FILE)).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "closed to other accounts");
        }
        let logged = wms_log::redact::redact("the setup code is QWERT-YUIOP, said the console");
        assert!(!logged.contains("QWERT-YUIOP"), "{logged}");
        forget_setup_code(folder.path());
        assert!(!folder.path().join(SETUP_CODE_FILE).exists());
        forget_setup_code(folder.path());
    }

    #[tokio::test]
    async fn the_list_shows_every_account_with_its_kind() {
        let (_folder, db, _core) = server_with_accounts().await;
        let (done, shown) = run(&db, args(None, true, false, false), "").await;
        done.unwrap();
        assert!(shown.contains("\"Ada\"") && shown.contains("Administrator"), "{shown}");
        assert!(shown.contains("\"-dash\"") && shown.contains("Kids"), "{shown}");
    }

    #[tokio::test]
    async fn a_password_comes_from_input_a_prompt_or_the_generator_never_the_command_line() {
        let (_folder, db, core) = server_with_accounts().await;
        let origin = wms_core::Origin {
            address: "127.0.0.1".parse().unwrap(),
            here: true,
            home: true,
            secure: false,
            proxied: false,
        };
        let sign_in = |name: &'static str, password: &'static str| {
            let core = core.clone();
            async move { core.sign_in(name, Some(password.into()), None, "d".into(), origin).await }
        };

        // From one line of input, ignoring the account name's capitals; a weak one is said to be.
        let (done, shown) = run(&db, args(Some("ADA"), false, false, true), "12345678901\nignored\n").await;
        done.unwrap();
        assert!(shown.contains("changed") && shown.contains("easy to guess"), "{shown}");
        sign_in("ada", "12345678901").await.unwrap();

        // Typed at the prompt.
        let (done, _) = run(&db, args(Some("ada"), false, false, false), "").await;
        done.unwrap();
        sign_in("ada", "typed password").await.unwrap();

        // Made up, and shown once; 20 characters that are easy to read.
        let (done, shown) = run(&db, args(Some("-dash"), false, true, false), "").await;
        done.unwrap();
        let made = shown.lines().find(|l| l.starts_with("    ")).unwrap().trim().to_owned();
        assert_eq!(made.len(), 20, "{shown}");
        assert!(made.chars().all(|c| c.is_ascii_alphanumeric() && !"0O1lI".contains(c)), "{made}");
        core.sign_in("-dash", Some(made), None, "d".into(), origin).await.unwrap();

        // An account that isn't there, a password that's too short, and an empty line change nothing.
        let (done, _) = run(&db, args(Some("nobody"), false, false, true), "whatever it is").await;
        assert!(matches!(done, Err(Error::NoAccount(_))));
        let (done, _) = run(&db, args(Some("ada"), false, false, true), "short").await;
        assert!(matches!(done, Err(Error::Core(_))));
        let (done, _) = run(&db, args(Some("ada"), false, false, true), "").await;
        assert!(matches!(done, Err(Error::Core(_))));
        sign_in("ada", "typed password").await.unwrap();
    }
}
