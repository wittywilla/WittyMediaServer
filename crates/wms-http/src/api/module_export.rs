// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a module keeps, as a file an administrator takes away.

use axum::response::Response;
use http::{HeaderValue, header};
use wms_api::{Outcome, server::ModuleExportApi};

use super::modules::said;
use crate::{App, Caller};

impl ModuleExportApi for App {
    async fn export_module_data(&self, caller: Caller, module_id: String) -> Outcome<Response> {
        let by = caller.viewer()?.account.id;
        let mut answer = self.running_modules()?.export(&module_id).await.map_err(said)?;
        tracing::info!(module = module_id, by, "a module's data was exported");
        // The name is the module's id, which has no more than letters, digits, dots, dashes and underscores.
        let name = format!("attachment; filename=\"{module_id}.zip\"");
        let headers = answer.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        let name = HeaderValue::from_str(&name).map_err(|_| wms_api::Problem::not_found())?;
        headers.insert(header::CONTENT_DISPOSITION, name);
        Ok(answer.into())
    }
}
