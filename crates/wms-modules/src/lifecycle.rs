// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a module is told of its own life: that it was installed, that a new version takes over, that it was turned on
//! or off, and that it's being removed. What it was told is kept, so it hears of each step once, however often the
//! server or the module starts, and hears again of one that was cut off.
//!
//! Nothing of a module runs before an administrator agreed to what it asks for. So it hears that it was installed when
//! it runs for the first time, not when its files arrive.

use std::{sync::PoisonError, time::Duration};

use rusqlite::{OptionalExtension, params};
use witty_api::{
    Problem,
    module::{Install, ModuleClient, Uninstall, Upgrade},
};

use crate::{Error, Inner, Modules};

/// How long a module may take to set itself up, or to take over from an earlier version.
const SETTING_UP: Duration = Duration::from_secs(5 * 60);

/// How long the server waits for a module it turns on or off, or removes.
const TOLD: Duration = Duration::from_secs(30);

/// One step in a module's life, as Module API 7 has them.
#[derive(Debug, Clone)]
enum Step {
    Install(Install),
    Upgrade(Upgrade),
    Enable,
    Quiesce,
    Restored,
    Disable,
    Uninstall(Uninstall),
}

/// Whether version `now` is earlier than `before`.
fn earlier(now: &str, before: &str) -> bool {
    wms_update::version::newer(before, now) == Some(true)
}

impl Inner {
    /// Tells a module that runs of a step, through its main process. A module without one has nobody to tell.
    async fn take_step(&self, id: &str, step: Step) -> Result<(), Problem> {
        let running = self.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned();
        let Some(m) = running else { return Ok(()) };
        let Some((name, process)) = m.manifest.main().and_then(|n| m.processes.get(n).map(|p| (n, p))) else {
            return Ok(());
        };
        let within =
            if matches!(step, Step::Install(_) | Step::Upgrade(_) | Step::Restored) { SETTING_UP } else { TOLD };
        let asked = crate::asked(self, id, &m, None, None, name, within);
        let told = async {
            let lease = process.acquire().await?;
            let client = ModuleClient(lease.client(&asked)?.0.within(within));
            match &step {
                Step::Install(b) => client.lifecycle_install(b).await,
                Step::Upgrade(b) => client.lifecycle_upgrade(b).await,
                Step::Enable => client.lifecycle_enable().await,
                Step::Quiesce => client.lifecycle_quiesce().await,
                Step::Restored => client.lifecycle_restore().await,
                Step::Disable => client.lifecycle_disable().await,
                Step::Uninstall(b) => client.lifecycle_uninstall(b).await,
            }
        };
        // Starting it counts too.
        tokio::time::timeout(within, told).await.unwrap_or_else(|_| {
            let why = format!("{id} took longer than {} seconds", within.as_secs());
            Err(Problem::unreachable(why))
        })
    }

    /// The same, where a module that can't be told changes nothing: the log has why.
    async fn mention(&self, id: &str, step: Step) {
        if let Err(p) = self.take_step(id, step.clone()).await {
            tracing::warn!(module = id, ?step, code = p.code, why = p.detail, "a module couldn't be told");
        }
    }
}

impl Modules {
    /// Tells a module that was just started what it hasn't heard yet: that it was installed or that this version takes
    /// over, and that it's on. An error means that it couldn't set itself up, and mustn't stay on in this version. It
    /// has to run already, as it may use the Host API meanwhile.
    pub(crate) async fn welcome(&self, id: &str, version: &str) -> Result<(), Error> {
        let asked = id.to_owned();
        let read = self.0.db.read(move |c| {
            let sql = "SELECT version, is_on, restored FROM module_told WHERE module = ?1";
            let row =
                |r: &rusqlite::Row<'_>| Ok(((r.get::<_, String>(0)?, r.get::<_, bool>(1)?), r.get::<_, bool>(2)?));
            Ok::<_, Error>(c.query_row(sql, [asked], row).optional()?)
        });
        let (told, restored) = read.await?.unzip();
        let step = match &told {
            None => Some(Step::Install(Install { version: version.into() })),
            // One that went back did this already, and doesn't know the version after it.
            Some((before, _)) if before == version || earlier(version, before) => None,
            Some((before, _)) => Some(Step::Upgrade(Upgrade { from: before.clone(), to: version.into() })),
        };
        if let Some(step) = step {
            tracing::info!(module = id, version, ?step, "a module sets itself up");
            self.0.take_step(id, step).await.map_err(|p| {
                let why = if p.detail.is_empty() { p.title } else { p.detail };
                Error::Invalid(format!("{id} {version} couldn't set itself up: {why}"))
            })?;
        }
        if restored == Some(true) {
            self.tell_restored(id).await?;
        }
        if told.as_ref().is_some_and(|(v, on)| v == version && *on) {
            return Ok(());
        }
        let row = (id.to_owned(), version.to_owned());
        let write = self.0.db.write(move |tx| {
            let sql = "INSERT INTO module_told (module, version, is_on) VALUES (?1, ?2, 1)
                       ON CONFLICT (module) DO UPDATE SET version = ?2, is_on = 1";
            tx.execute(sql, params![row.0, row.1])?;
            Ok::<_, Error>(())
        });
        write.await?;
        if !told.is_some_and(|(_, on)| on) {
            self.0.mention(id, Step::Enable).await;
        }
        Ok(())
    }

    /// Tells a module that what it keeps came back from a backup, so that it reads it again and puts right what it has
    /// elsewhere. One that can't be told now is told the next time it starts.
    async fn tell_restored(&self, id: &str) -> Result<(), Error> {
        match self.0.take_step(id, Step::Restored).await {
            Ok(()) => tracing::info!(module = id, "a module was told that its data was restored"),
            // It has nothing to do for it.
            Err(p) if p.code == "WM3001" => {}
            Err(p) => {
                tracing::warn!(
                    module = id,
                    code = p.code,
                    why = p.detail,
                    "a module couldn't be told that its data was restored"
                );
                return Ok(());
            }
        }
        let row = id.to_owned();
        let write = self.0.db.write(move |tx| {
            tx.execute("UPDATE module_told SET restored = 0 WHERE module = ?1", [row])?;
            Ok::<_, Error>(())
        });
        write.await
    }

    /// Tells a module that it's being turned off, before it stops, if it was told that it's on.
    pub(crate) async fn turning_off(&self, id: &str) -> Result<(), Error> {
        let row = id.to_owned();
        let write = self.0.db.write(move |tx| {
            Ok::<_, Error>(tx.execute("UPDATE module_told SET is_on = 0 WHERE module = ?1 AND is_on = 1", [row])?)
        });
        if write.await? > 0 {
            self.0.mention(id, Step::Disable).await;
        }
        Ok(())
    }

    /// Asks a module that runs to finish what it's writing, before it stops for its data to be copied.
    pub(crate) async fn quiesce(&self, id: &str) {
        self.0.mention(id, Step::Quiesce).await;
    }

    /// Tells a module that it's being removed, before it stops. One that is off isn't started for it: it was turned
    /// off for a reason. Put back later, it hears that it was installed again.
    pub(crate) async fn being_removed(&self, id: &str, remove_data: bool) -> Result<(), Error> {
        self.0.mention(id, Step::Uninstall(Uninstall { remove_data })).await;
        let row = id.to_owned();
        let write = self.0.db.write(move |tx| {
            tx.execute("DELETE FROM module_told WHERE module = ?1", [row])?;
            Ok::<_, Error>(())
        });
        write.await
    }
}

#[cfg(test)]
mod tests {
    use super::earlier;

    #[test]
    fn an_earlier_version_is_told_from_a_later_one() {
        assert!(earlier("1.2.0", "1.10.0"));
        assert!(!earlier("1.10.0", "1.2.0"));
        assert!(!earlier("1.0.0", "1.0.0"));
    }
}
