// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Commands about accounts.

use wms_core::Db;

use super::Error;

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
