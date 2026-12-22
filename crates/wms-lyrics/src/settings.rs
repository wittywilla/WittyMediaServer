// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the owner chose about online lyrics. Everything is off until they turn it on.

use std::net::IpAddr;

use wms_metadata::Secret;

/// The longest mirror address or key taken.
const MAX_SETTING: usize = 2048;

/// The owner's choices.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Whether lyrics may be looked up online at all. Off by default.
    pub online: bool,
    /// Whether the public LRCLIB service is one of the places asked. On by default, once online is on.
    pub lrclib: bool,
    /// The owner's own copy of LRCLIB; empty for none.
    pub mirror: String,
    /// The owner's Musixmatch key; empty for none.
    pub musixmatch_key: Secret,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { online: false, lrclib: true, mirror: String::new(), musixmatch_key: Secret::new("") }
    }
}

impl Settings {
    /// Whether there is anywhere to ask.
    pub fn any_source(&self) -> bool {
        self.online && (self.lrclib || !self.mirror.trim().is_empty() || !self.musixmatch_key.is_empty())
    }

    /// Whether these can be saved, and if not, what is wrong.
    pub fn check(&self) -> Result<(), &'static str> {
        check_mirror(&self.mirror)?;
        let key = self.musixmatch_key.expose();
        if key.len() > MAX_SETTING || key.chars().any(char::is_control) {
            return Err("that isn't a Musixmatch key");
        }
        Ok(())
    }
}

/// A mirror's address: empty, or `http` or `https` with a host and no user name, password or query. It may be on the
/// home network; a link-local, multicast or unspecified address is refused here and again when connecting.
pub fn check_mirror(address: &str) -> Result<(), &'static str> {
    const WRONG: &str = "a lyrics mirror is an http or https address, without a user name";
    let a = address.trim();
    if a.is_empty() {
        return Ok(());
    }
    let u = url::Url::parse(a).map_err(|_| WRONG)?;
    if a.len() > MAX_SETTING
        || !matches!(u.scheme(), "http" | "https")
        || u.host_str().is_none_or(str::is_empty)
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
    {
        return Err(WRONG);
    }
    let literal: Option<IpAddr> = u.host_str().and_then(|h| h.trim_matches(['[', ']']).parse().ok());
    if literal.is_some_and(|ip| !wms_metadata::http::is_home_or_public_ip(ip)) {
        return Err("a lyrics mirror can't be at that address");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_until_turned_on() {
        let mut s = Settings::default();
        assert!(!s.any_source() && !s.online && s.lrclib);
        s.online = true;
        assert!(s.any_source());
        s.lrclib = false;
        assert!(!s.any_source());
        s.musixmatch_key = Secret::new("k");
        assert!(s.any_source());
        assert!(!format!("{s:?}").contains("\"k\""), "the key is not shown");
    }

    #[test]
    fn mirror_addresses() {
        for good in [
            "",
            "https://lyrics.example",
            "http://192.168.1.20:3300/lrclib/",
            "http://localhost:3300",
            "http://[fd00::2]/",
        ] {
            assert!(check_mirror(good).is_ok(), "{good}");
        }
        for bad in [
            "lyrics.example",
            "ftp://lyrics.example",
            "http://",
            "http://me:pw@lyrics.example",
            "http://lyrics.example/?a=b",
            "http://169.254.169.254",
            "http://[fe80::1]",
            // Link-local in disguise.
            "http://[::ffff:169.254.169.254]",
            "http://[64:ff9b::a9fe:a9fe]",
            "http://[2002:a9fe:a9fe::1]",
            "http://2852039166",
            "http://0.0.0.0",
        ] {
            assert!(check_mirror(bad).is_err(), "{bad}");
        }
    }
}
