// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::net::IpAddr;

use subtle::ConstantTimeEq;

use crate::{Core, Error, Origin, Role, SignedIn, Turn, accounts, sessions};

/// Letters and digits that aren't mistaken for one another.
const LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// `count` random ones, worth five bits each.
pub(crate) fn letters(count: usize) -> Result<String, Error> {
    let mut random = vec![0; count];
    getrandom::fill(&mut random).map_err(|e| Error::Crypto(e.to_string()))?;
    Ok(random.iter().map(|b| LETTERS[usize::from(b % 32)] as char).collect())
}

/// Ten characters, in two groups.
pub(crate) fn code() -> Result<String, Error> {
    let letters = letters(10)?;
    Ok(format!("{}-{}", &letters[..5], &letters[5..]))
}

/// Letters and digits that aren't easily misread when copied off a screen.
const TEMPORARY: &[u8] = b"abcdefghjkmnpqrstuvwxyzABCDEFGHJKMNPQRSTUVWXYZ23456789";

/// A random password of 20 characters, about 115 bits, for an account whose owner can't sign in.
pub fn temporary_password() -> Result<String, Error> {
    // A plain remainder would favour the first letters, so bytes from the unevenly covered end are skipped.
    let limit = 256 - 256 % TEMPORARY.len();
    let mut out = String::new();
    while out.len() < 20 {
        let mut random = [0u8; 32];
        getrandom::fill(&mut random).map_err(|e| Error::Crypto(e.to_string()))?;
        for byte in random {
            if usize::from(byte) < limit && out.len() < 20 {
                out.push(TEMPORARY[usize::from(byte) % TEMPORARY.len()] as char);
            }
        }
    }
    Ok(out)
}

impl Core {
    /// Whether the first account still has to be made.
    pub async fn setup_required(&self) -> Result<bool, Error> {
        let read = self.inner.db.read(|c| Ok::<bool, Error>(accounts::none(c)?));
        read.await
    }

    /// Waits until the first account has been made, so that the setup code kept for people at the server can go. A
    /// server that's set up never calls it.
    pub async fn wait_for_setup(&self) {
        self.inner.set_up.notified().await;
    }

    /// The code that proves someone can see the server's own screen. Made fresh at every start.
    pub fn setup_code(&self) -> &str {
        &self.inner.setup_code
    }

    /// Checks a setup code, counting wrong ones against the address like wrong passwords. Whoever may use the setup
    /// code on a server with no accounts may also bring a backup back, so this is shared.
    pub fn check_setup_code(&self, code: &str, address: IpAddr) -> Result<(), Error> {
        self.inner.guessing.begin(address, None)?;
        let tidy = |s: &str| s.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_uppercase();
        if !bool::from(tidy(code).as_bytes().ct_eq(tidy(self.setup_code()).as_bytes())) {
            return Err(Error::SetupCode);
        }
        self.inner.guessing.right(address, None);
        Ok(())
    }

    /// Makes the first account, an administrator, and signs it in. `code` is `None` only for someone at the server's
    /// own computer.
    pub async fn create_first_account(
        &self,
        name: &str,
        password: String,
        device: String,
        code: Option<&str>,
        origin: Origin,
    ) -> Result<SignedIn, Error> {
        const DONE: Error = Error::Conflict("This server is already set up. Sign in instead.");
        // Asked first, so that a server that's set up never says whether a code was right.
        if !self.setup_required().await? {
            return Err(DONE);
        }
        if let Some(code) = code {
            self.check_setup_code(code, origin.address)?;
        }
        accounts::check_password(Role::Admin, &password, "/password")?;
        let weak = accounts::is_weak_password(name, &password);
        let hash = self.inner.passwords.hash(Turn::from_home(code.is_none()), password).await?;
        let new = accounts::New::check(name, Role::Admin, Some(hash), None)?.weak(Some(weak));
        let write = self.inner.db.write(move |tx| {
            // Asked again inside the write: two people may have got this far at once.
            if !accounts::none(tx)? {
                return Err(DONE);
            }
            if crate::upgrade::under_way(tx)? {
                return Err(Error::Conflict("This server is bringing over an earlier server's data."));
            }
            crate::first_run::begun(tx)?;
            let account = new.insert(tx)?;
            sessions::issue(tx, account, &device, Some(&origin))
        });
        let signed_in = write.await?;
        self.inner.set_up.notify_one();
        tracing::info!(account = signed_in.account.id, "the first account was made");
        Ok(signed_in)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn origin() -> Origin {
        Origin { address: "127.0.0.1".parse().unwrap(), here: true, home: true, secure: false, proxied: false }
    }

    #[test]
    fn a_temporary_password_is_twenty_characters_that_are_easy_to_read() {
        let (one, two) = (temporary_password().unwrap(), temporary_password().unwrap());
        assert_ne!(one, two);
        for password in [one, two] {
            assert_eq!(password.len(), 20);
            assert!(password.chars().all(|c| TEMPORARY.contains(&(c as u8))), "{password}");
        }
    }

    #[test]
    fn a_setup_code_is_two_groups_of_five() {
        let code = code().unwrap();
        let (first, second) = code.split_once('-').unwrap();
        assert_eq!((first.len(), second.len()), (5, 5));
    }

    /// The code kept for people at the server goes once the first account exists, and not before.
    #[tokio::test]
    async fn setup_finishes_when_the_first_account_is_made() {
        let folder = tempfile::tempdir().unwrap();
        let core = Core::new(wms_db::Db::open(folder.path()).unwrap()).await.unwrap();
        assert!(core.setup_required().await.unwrap());
        let waiting = tokio::spawn({
            let core = core.clone();
            async move { core.wait_for_setup().await }
        });
        tokio::task::yield_now().await;
        assert!(!waiting.is_finished());
        // Too short, and not set up.
        let short = core.create_first_account("Ada", "short".into(), "d".into(), None, origin()).await;
        assert!(matches!(short, Err(Error::Invalid { .. })));
        assert!(core.setup_required().await.unwrap());
        core.create_first_account("Ada", "a good password".into(), "d".into(), None, origin()).await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), waiting).await.unwrap().unwrap();
        assert!(!core.setup_required().await.unwrap());
        let again = core.create_first_account("Bob", "a good password".into(), "d".into(), None, origin()).await;
        assert!(matches!(again, Err(Error::Conflict(_))));
    }
}
