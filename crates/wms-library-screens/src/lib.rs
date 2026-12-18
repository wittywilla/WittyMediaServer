// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The library's side of the pages: it answers the catalogue's data sources (what to continue, what is new, a show's
//! episodes, a title's cast) and says what a title's page is about, for whoever is asking, with their limits applied in
//! every query. It holds no questions of its own: each source reads the library through the functions the routes use.

mod shown;
mod sources;
mod titles;

use std::sync::Arc;

use wms_core::Core;
use wms_library::Library;
use wms_screens::{Ask, BoxFuture, Builder, Source, SourceError, SourceRequest, SourceResult};

/// An answer to one question.
pub(crate) type Answer<'a, T = SourceResult> = BoxFuture<'a, Result<T, SourceError>>;

/// What answers for the library.
#[derive(Debug, Clone)]
pub struct LibrarySources {
    pub(crate) library: Library,
    pub(crate) core: Core,
}

/// A failure of the library, told to the page without the details: they are for the log.
pub(crate) fn failed(error: wms_library::Error) -> SourceError {
    match error {
        wms_library::Error::NotFound => SourceError::NotFound,
        other => {
            tracing::warn!(%other, "a page's data source failed");
            SourceError::Failed("The library couldn't answer this just now.".into())
        }
    }
}

impl LibrarySources {
    /// Answers for this library, for people of this server's rules.
    pub fn new(library: Library, core: Core) -> LibrarySources {
        LibrarySources { library, core }
    }

    /// Registers what the library answers where the pages are put together.
    #[must_use]
    pub fn register(self, builder: Builder) -> Builder {
        let this = Arc::new(self);
        builder.source(this.clone()).titles(this)
    }
}

impl Source for LibrarySources {
    fn types(&self) -> &[&'static str] {
        sources::TYPES
    }

    fn items<'a>(&'a self, ask: &'a Ask, mut req: SourceRequest) -> Answer<'a> {
        // A source's own `limit` is how many it gives in all; the device still pages them.
        let cap = usize::try_from(wms_library_cap(&req)).unwrap_or(0);
        if cap > 0 {
            if req.offset >= cap {
                return Box::pin(async { Ok(SourceResult::default()) });
            }
            req.limit = req.limit.min(cap - req.offset);
        }
        let offset = req.offset;
        let fut = self.dispatch(ask, req);
        Box::pin(async move {
            let mut result = match fut.await {
                // What isn't this person's to see is the same as nothing.
                Err(SourceError::NotFound) => SourceResult::default(),
                other => other?,
            };
            if cap > 0 {
                if offset + result.items.len() >= cap {
                    result.more = false;
                }
                if result.total > cap {
                    result.total = cap;
                }
            }
            Ok(result)
        })
    }
}

fn wms_library_cap(req: &SourceRequest) -> i64 {
    use witty_screens::PropsExt;
    req.source.int("limit", 0).max(0)
}
