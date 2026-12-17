// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::sync::Arc;

use http::Uri;

/// When a request may follow redirects: at most `max` of them, each only to an address `allow` accepts.
#[derive(Clone)]
pub struct Redirects {
    /// The most redirects followed.
    pub max: u32,
    /// Says whether an address may be followed to.
    pub allow: Arc<dyn Fn(&Uri) -> bool + Send + Sync>,
}

impl Redirects {
    /// Follow up to `max` redirects, each to an address `allow` accepts.
    pub fn new(max: u32, allow: impl Fn(&Uri) -> bool + Send + Sync + 'static) -> Redirects {
        Redirects { max, allow: Arc::new(allow) }
    }
}

/// Works out the address a `Location` header points to, from the address that was asked.
pub(crate) fn resolve(base: &Uri, location: &str) -> Option<Uri> {
    let location = location.split('#').next()?.trim();
    if location.is_empty() {
        return None;
    }
    let scheme = base.scheme_str()?;
    let authority = base.authority()?;
    let full = if location.contains("://") {
        location.to_owned()
    } else if let Some(rest) = location.strip_prefix("//") {
        format!("{scheme}://{rest}")
    } else if location.starts_with('/') {
        format!("{scheme}://{authority}{location}")
    } else {
        let dir = base.path().rsplit_once('/').map_or("", |(d, _)| d);
        format!("{scheme}://{authority}{dir}/{location}")
    };
    full.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(base: &str, loc: &str) -> Option<String> {
        resolve(&base.parse().ok()?, loc).map(|u| u.to_string())
    }

    #[test]
    fn resolves_every_form_of_location() {
        assert_eq!(r("http://a.test/x/y?q=1", "/z").as_deref(), Some("http://a.test/z"));
        assert_eq!(r("http://a.test/x/y", "z").as_deref(), Some("http://a.test/x/z"));
        assert_eq!(r("http://a.test/x/y", "//b.test/p").as_deref(), Some("http://b.test/p"));
        assert_eq!(r("http://a.test/x", "https://c.test/#frag").as_deref(), Some("https://c.test/"));
        assert_eq!(r("http://a.test/x", ""), None);
    }
}
