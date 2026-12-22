// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an app's error report becomes in the log. A program of its own, with this one test: `tracing` remembers for each
//! log line whether anyone wants it, and a test that reaches the line first with nobody listening would turn it off here.

use wms_log::client_errors::{ClientErrors, Report};

#[test]
fn reports_are_recorded_under_clients_and_cleaned() {
    let dir = tempfile::tempdir().expect("dir");
    let log = wms_log::start(dir.path(), "error").expect("start");
    let report: Report = serde_json::from_str(
        r#"{"kind":"player","message":"MEDIA_ERR_DECODE at https://h/x?token=abc123","app":"web 1.0"}"#,
    )
    .expect("report");
    ClientErrors::new().record("phone", &report).expect("recorded");
    let recent = log.logger().recent();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].cat, "clients");
    assert_eq!(recent[0].attr("kind"), Some("player"));
    assert!(!recent[0].msg.contains("abc123"));
}
