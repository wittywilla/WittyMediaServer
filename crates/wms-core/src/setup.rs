// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::net::IpAddr;

use subtle::ConstantTimeEq;

use crate::{Core, Error, Role, SignedIn, Turn, accounts, sessions};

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

impl Core {
    /// Whether the first account still has to be made.
    pub async fn setup_required(&self) -> Result<bool, Error> {
        let read = self.inner.db.read(|c| Ok::<bool, Error>(accounts::none(c)?));
        read.await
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
        address: IpAddr,
    ) -> Result<SignedIn, Error> {
        const DONE: Error = Error::Conflict("This server is already set up. Sign in instead.");
        // Asked first, so that a server that's set up never says whether a code was right.
        if !self.setup_required().await? {
            return Err(DONE);
        }
        if let Some(code) = code {
            self.check_setup_code(code, address)?;
        }
        let new = accounts::New::check(
            name,
            Role::Admin,
            Some(self.inner.passwords.hash(Turn::from_home(code.is_none()), password).await?),
            None,
        )?;
        let write = self.inner.db.write(move |tx| {
            // Asked again inside the write: two people may have got this far at once.
            if !accounts::none(tx)? {
                return Err(DONE);
            }
            let account = new.insert(tx)?;
            sessions::issue(tx, account, &device)
        });
        let signed_in = write.await?;
        tracing::info!(account = signed_in.account.id, "the first account was made");
        Ok(signed_in)
    }
}
