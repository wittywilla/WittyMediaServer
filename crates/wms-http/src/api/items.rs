// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Titles. Only what a reader needs is here: the rest is built with the library routes.

use axum::response::Response;
use witty_client_api::types::*;
use wms_api::{Outcome, server::ItemsApi};

use crate::{App, Caller};

impl ItemsApi for App {
    async fn get_reader(&self, caller: Caller, item_id: String) -> Outcome<Reading> {
        Ok(self.reading(&caller, &item_id).await?.into())
    }

    async fn get_reader_page(&self, caller: Caller, item_id: String, n: String) -> Outcome<Response> {
        Ok(self.reader_page(&caller, &item_id, &n).await?.into())
    }

    async fn get_reader_chapter(
        &self,
        caller: Caller,
        item_id: String,
        query: GetReaderChapterQuery,
    ) -> Outcome<Response> {
        Ok(self.reader_chapter(&caller, &item_id, &query.path).await?.into())
    }

    async fn search_reader(&self, caller: Caller, item_id: String, query: SearchReaderQuery) -> Outcome<ReaderHits> {
        Ok(self.reader_search(&caller, &item_id, &query.q).await?.into())
    }
}
