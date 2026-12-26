// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
#![no_main]
use libfuzzer_sys::fuzz_target;
use witty_format::cut::on_cut;
use witty_format::share::{Along, summary};
use witty_format::{Document, Package, info};

// The container: a file as it comes, opened, loaded whole, written again, seen as each of its cuts and shared.
fuzz_target!(|data: &[u8]| {
    let _ = Document::open(std::io::Cursor::new(data));
    let Ok(p) = Package::load(data) else { return };
    if let Ok(bytes) = p.to_bytes() {
        Package::load(&bytes).expect("what was written is read again");
    }
    for (_, cut) in p.doc.entries("/cuts") {
        let doc = on_cut(&p.doc, cut.get("id").and_then(|i| i.as_str()).unwrap_or(""));
        let _ = (info::segments(&doc), info::chapters(&doc), info::filters(&doc));
    }
    if let Ok(copy) = p.to_share(Along::default()) {
        let _ = summary(&copy.doc);
    }
});
