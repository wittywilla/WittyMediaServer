// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What modules ask about the server itself: its libraries, its people, and what and where it is. The server gives the
//! answers with [`crate::Modules::set_server`]; this crate checks who may have them.

use crate::Inner;
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};
use witty_api::{
    Problem,
    host::{ActivityPut, Library, RatingValue, ServerInfo, User},
    module::Person,
};

/// An answer of the server, once it has it.
pub type Answer<'a, T> = Pin<Box<dyn Future<Output = Result<T, Problem>> + Send + 'a>>;

/// The server, as the Host API asks it for modules. Whether the module may ask is settled before.
pub trait Server: Send + Sync + 'static {
    /// The libraries the person with this account may open; every library when the call acts for nobody.
    fn libraries(&self, person: Option<i64>) -> Answer<'_, Vec<Library>>;

    /// Everyone with an account, without contact details.
    fn users(&self) -> Answer<'_, Vec<User>>;

    /// The server's address, name and version.
    fn info(&self) -> Answer<'_, ServerInfo>;

    /// Someone with an account, as a module is told of them; not there (404) when nobody has it.
    fn person(&self, id: i64) -> Answer<'_, Person>;

    /// Whether the limits of the person with this account allow each rating, in the order asked; not there (404) when
    /// nobody has the account. The systems are `us-tv`, `mpaa` and `age`.
    fn ratings_allowed(&self, person: i64, ratings: Vec<RatingValue>) -> Answer<'_, Vec<bool>>;

    /// How many play something now.
    fn playing(&self) -> usize;

    /// Shows what a module is doing on the Tasks page, by a key of the module's own, or takes it away. It must not
    /// wait.
    fn activity(&self, module: &str, key: &str, now: Option<ActivityPut>);

    /// What a module was doing broke off, as its process crashed: it goes from what is being done, and is kept as
    /// failed, with why. It must not wait.
    fn activity_failed(&self, module: &str, key: &str, why: &str);
}

/// How long a call waits for a server that is still starting: modules start before the server is all there.
const STARTING: Duration = Duration::from_secs(10);

impl Inner {
    /// The server, once it's given.
    pub(crate) async fn server(&self) -> Result<Arc<dyn Server>, Problem> {
        match tokio::time::timeout(STARTING, self.server.wait()).await {
            Ok(s) => Ok(s.clone()),
            Err(_) => Err(Problem::new(503, "WM5004", "The server is starting", "it can't answer this yet")
                .fix("Ask again in a little while.")),
        }
    }
}
