// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Packages of modules for tests, here and in the server's own (crates/wms-server/src/module_host.rs).

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{io::Write, path::Path};

/// A package of a module, signed with the key of its folder (a new one the first time): its manifest, its routes and its other files.
pub fn package(dir: &Path, manifest: &Value, more: &[(&str, Value)]) -> std::path::PathBuf {
    let op = |id: &str, auth: &str| {
        format!(r#"{{"operationId":"{id}","x-witty-auth":"{auth}","responses":{{"200":{{}}}}}}"#)
    };
    let routes = format!(
        r#"{{"openapi":"3.1.0","info":{{"title":"T","version":"1"}},"paths":{{"/hello":{{"get":{}}},"/who":{{"get":{}}},"/admin":{{"post":{}}}}}}}"#,
        op("hello", "user"),
        op("who", "user"),
        op("admin", "admin")
    );
    let program = format!("bin/{}/main{}", wms_modules::platform(), if cfg!(windows) { ".exe" } else { "" });
    let mut files = std::collections::BTreeMap::from([
        ("api.json".to_owned(), routes.into_bytes()),
        (program, b"started from the test's own program".to_vec()),
        ("witty.json".to_owned(), manifest.to_string().into_bytes()),
    ]);
    files.extend(more.iter().map(|(n, v)| ((*n).to_owned(), v.to_string().into_bytes())));
    let digests: String = files
        .iter()
        .map(|(n, b)| format!("{}  {n}\n", Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect::<String>()))
        .collect();
    let file = dir.join(format!("{}.wmod", manifest["id"].as_str().unwrap()));
    let mut z = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
    let o = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
    for (name, bytes) in files.iter().chain([(&"META-INF/DIGESTS".to_owned(), &digests.into_bytes())]) {
        z.start_file(name.as_str(), o).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap();
    let key = dir.join("key");
    if !key.exists() {
        std::fs::write(&key, witty_engine::pack::keygen().0).unwrap();
    }
    witty_engine::pack::sign(&file, &key).unwrap();
    file
}

/// A manifest, with what the module asks for, as the capabilities and whether each is optional.
pub fn manifest(id: &str, asks: &[(&str, bool)], more: Value) -> Value {
    let asks: Vec<Value> = asks
        .iter()
        .map(|(c, optional)| json!({"capability": c, "why": "The test needs it.", "optional": optional}))
        .collect();
    let mut m = json!({"id":id,"name":"Echo","version":"1.0.0","publisher":"someone","license":"MIT","status":"stable",
        "summary":"Says hello.","api":"7","server":">=0.10.0-alpha","routes":"api.json",
        "processes":{"main":{"limits":{"memory":"100MB","cpu":1}}},
        "permissions": asks});
    if let (Some(m), Some(more)) = (m.as_object_mut(), more.as_object()) {
        m.extend(more.clone());
    }
    m
}
