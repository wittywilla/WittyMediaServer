// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The owner's remote access choices: the `remoteAccess` setting, the two start-up keys that
//! outrank it, and what the server's running state is built from them.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{
    https::{HttpsConfig, HttpsMode},
    net::{Policy, Where, parse_nets},
};

/// The setting's name in the database.
pub const SETTING_KEY: &str = "remoteAccess";

/// The setting for finding the server on the home network, as the database holds it.
pub const LAN_DISCOVERY_KEY: &str = "lanDiscovery";

/// Reads the `lanDiscovery` setting: on unless it says `0`.
pub fn lan_discovery_on(stored: Option<&str>) -> bool {
    stored.map(str::trim).is_none_or(|v| v != "0")
}

/// The owner's choices, saved as one setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RemoteSettings {
    /// Connections from away are allowed.
    pub enabled: bool,
    /// tailscale, netbird, router, proxy or vps; empty for none.
    pub method: String,
    /// The address people use from away, `https://` only.
    pub public_url: String,
    /// Reverse proxies whose forwarded headers are believed.
    pub trusted_proxies: String,
    /// Extra networks that count as home.
    pub home_nets: String,
    /// Networks that count as away.
    pub away_nets: String,
    /// The tallest picture sent from away; 0 is no limit.
    pub max_height: u32,
    /// The most bits per second sent from away, such as `4M`; empty is no limit.
    pub max_bitrate: String,
    /// off, acme or cert.
    pub https_mode: String,
    /// The port the encrypted listener uses.
    pub https_port: u32,
    /// The domain a Let's Encrypt certificate is for.
    pub domain: String,
    /// Where Let's Encrypt writes about the certificate (optional).
    pub email: String,
    /// Let's Encrypt's subscriber agreement was accepted.
    pub accept_terms: bool,
    /// The owner's own certificate file, a full path.
    pub cert_file: String,
    /// The key for that certificate, a full path.
    pub key_file: String,
    /// Ask the home router to forward the port.
    pub port_mapping: bool,
    /// The port people use from outside.
    pub external_port: u32,
    /// Lets the internet in without encryption, for an owner who knows the risk.
    pub allow_plain_away: bool,
}

impl Default for RemoteSettings {
    fn default() -> Self {
        RemoteSettings {
            enabled: false,
            method: String::new(),
            public_url: String::new(),
            trusted_proxies: String::new(),
            home_nets: String::new(),
            away_nets: String::new(),
            max_height: 0,
            max_bitrate: String::new(),
            https_mode: "off".into(),
            https_port: 9443,
            domain: String::new(),
            email: String::new(),
            accept_terms: false,
            cert_file: String::new(),
            key_file: String::new(),
            port_mapping: false,
            external_port: 443,
            allow_plain_away: false,
        }
    }
}

/// Something in the settings can't be used. The message says what to change.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SettingsError {
    /// The way of connecting is not one of the known ones.
    #[error("unknown way of connecting")]
    Method,
    /// The outside address is malformed.
    #[error("the outside address should look like https://media.example.com")]
    PublicUrlShape,
    /// The outside address is not https.
    #[error("the outside address must start with https://: passwords must not cross the internet unencrypted")]
    PublicUrlPlain,
    /// A list of networks could not be read.
    #[error("{label}: {why}")]
    Nets {
        /// Which list.
        label: &'static str,
        /// What is wrong with it.
        why: String,
    },
    /// The resolution limit is not one of the choices.
    #[error("unknown resolution limit")]
    Height,
    /// The bitrate limit is out of range.
    #[error("the bitrate limit should be between 250k and 1000M")]
    Bitrate,
    /// The HTTPS port is not a port.
    #[error("the HTTPS port should be a number from 1 to 65535")]
    HttpsPort,
    /// The HTTPS port is the one the server already uses.
    #[error("the HTTPS port can't be the port the server already uses for home")]
    HttpsPortTaken,
    /// The outside port is not a port.
    #[error("the outside port should be a number from 1 to 65535")]
    ExternalPort,
    /// The email address looks wrong.
    #[error("that email address doesn't look right")]
    Email,
    /// Let's Encrypt needs a domain.
    #[error("Let's Encrypt needs a domain name, such as media.example.com")]
    Domain,
    /// The agreement was not accepted.
    #[error("Let's Encrypt asks you to accept its subscriber agreement first")]
    Terms,
    /// A certificate path is on another machine.
    #[error(
        "That folder is on another machine, and the server would sign in there with its own account, so it can't be chosen from this device. Put the files on the server's own disk."
    )]
    OtherMachine,
    /// A certificate path is not a full path.
    #[error("give the full path of both the certificate and its key")]
    FullPath,
    /// An unknown HTTPS mode.
    #[error("unknown HTTPS mode")]
    HttpsMode,
    /// Port mapping with no HTTPS.
    #[error("turn on HTTPS first: port mapping only ever opens the encrypted port")]
    MappingNeedsHttps,
}

/// A path Windows takes to another machine or a device: `\\host\share`, `//host/share`,
/// `\\?\UNC\...`, `\\.\pipe\`, and the NT spelling of the same, `\??\UNC\host\share`.
pub fn other_machine(p: &str) -> bool {
    let p = p.trim().replace('\\', "/");
    p.starts_with("//") || p.starts_with("/??/")
}

fn email_ok(e: &str) -> bool {
    let Some((local, domain)) = e.split_once('@') else { return false };
    let plain = |s: &str| !s.is_empty() && !s.chars().any(|c| c == '@' || c.is_whitespace());
    plain(local) && plain(domain) && domain.char_indices().any(|(i, c)| c == '.' && i > 0 && i + 1 < domain.len())
}

/// The part of an `https://` address after the scheme, when it is only a host and maybe a port.
fn host_of(url: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    if rest.is_empty() || rest.contains(['/', '?', '#', '@', ' ']) {
        return None;
    }
    Some((scheme, rest))
}

/// Reads a bit rate like `4M`, `250k` or `1500000`. Zero means none or unreadable.
pub fn parse_rate(s: &str) -> u64 {
    let s = s.trim();
    let (digits, mul) = match s.chars().last() {
        Some('k' | 'K') => (&s[..s.len() - 1], 1e3),
        Some('m' | 'M') => (&s[..s.len() - 1], 1e6),
        _ => (s, 1.0),
    };
    match digits.trim().parse::<f64>() {
        Ok(v) if v > 0.0 && v <= 1e12 && v.is_finite() => (v * mul) as u64,
        _ => 0,
    }
}

impl RemoteSettings {
    /// Reads the saved setting. Nothing saved is the defaults; saved text that can't be read is
    /// treated as off.
    pub fn load(stored: Option<&str>) -> RemoteSettings {
        match stored.map(str::trim).filter(|s| !s.is_empty()) {
            None => RemoteSettings::default(),
            Some(raw) => serde_json::from_str(raw).unwrap_or_else(|e| {
                tracing::warn!(target: "remote", err = %e, "remote access settings are unreadable; treating them as off");
                RemoteSettings::default()
            }),
        }
    }

    /// The setting as saved.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Checks and tidies the settings. `listen` is the address the server answers on at home.
    pub fn validate(&mut self, listen: &str) -> Result<(), SettingsError> {
        if !matches!(self.method.as_str(), "" | "tailscale" | "netbird" | "router" | "proxy" | "vps") {
            return Err(SettingsError::Method);
        }
        self.public_url = self.public_url.trim().trim_end_matches('/').to_string();
        if !self.public_url.is_empty() {
            let Some((scheme, _)) = host_of(&self.public_url) else { return Err(SettingsError::PublicUrlShape) };
            if !scheme.eq_ignore_ascii_case("https") {
                return Err(SettingsError::PublicUrlPlain);
            }
        }
        for (label, list) in [
            ("Trusted proxies", &self.trusted_proxies),
            ("Home networks", &self.home_nets),
            ("Away networks", &self.away_nets),
        ] {
            parse_nets(list).map_err(|e| SettingsError::Nets { label, why: e.to_string() })?;
        }
        if ![0, 360, 480, 720, 1080, 1440, 2160].contains(&self.max_height) {
            return Err(SettingsError::Height);
        }
        self.max_bitrate = self.max_bitrate.trim().to_string();
        if !self.max_bitrate.is_empty() {
            let b = parse_rate(&self.max_bitrate);
            if !(250_000..=1_000_000_000).contains(&b) {
                return Err(SettingsError::Bitrate);
            }
        }
        if self.https_port == 0 {
            self.https_port = 9443;
        }
        if self.https_port > 65535 {
            return Err(SettingsError::HttpsPort);
        }
        if listen.rsplit_once(':').is_some_and(|(_, p)| p == self.https_port.to_string()) {
            return Err(SettingsError::HttpsPortTaken);
        }
        if self.external_port == 0 {
            self.external_port = 443;
        }
        if self.external_port > 65535 {
            return Err(SettingsError::ExternalPort);
        }
        self.domain = self.domain.trim().to_ascii_lowercase();
        self.email = self.email.trim().to_string();
        if !self.email.is_empty() && !email_ok(&self.email) {
            return Err(SettingsError::Email);
        }
        match self.https_mode.as_str() {
            "" | "off" => self.https_mode = "off".into(),
            "acme" => {
                if !crate::https::valid_domain(&self.domain) {
                    return Err(SettingsError::Domain);
                }
                if !self.accept_terms {
                    return Err(SettingsError::Terms);
                }
            }
            "cert" => {
                self.cert_file = self.cert_file.trim().to_string();
                self.key_file = self.key_file.trim().to_string();
                if other_machine(&self.cert_file) || other_machine(&self.key_file) {
                    return Err(SettingsError::OtherMachine);
                }
                if !Path::new(&self.cert_file).is_absolute() || !Path::new(&self.key_file).is_absolute() {
                    return Err(SettingsError::FullPath);
                }
            }
            _ => return Err(SettingsError::HttpsMode),
        }
        if self.port_mapping && self.https_mode == "off" {
            return Err(SettingsError::MappingNeedsHttps);
        }
        Ok(())
    }
}

/// The start-up keys that outrank the setting: a flag, a variable or the config file.
#[derive(Debug, Clone, Default, PartialEq, Eq, clap::Args)]
pub struct RemoteConfig {
    /// Allow connections from outside the home network; normally set in Settings.
    #[arg(long = "remote-access", env = "WITTY_REMOTE_ACCESS", value_name = "BOOL", num_args = 0..=1, default_missing_value = "true")]
    pub remote_access: Option<bool>,
    /// Reverse proxies whose X-Forwarded-For is believed, as addresses or networks, comma separated.
    #[arg(long = "trusted-proxies", env = "WITTY_TRUSTED_PROXIES", value_name = "LIST")]
    pub trusted_proxies: Option<String>,
    /// The address people use from away, `https://` only. Setting it also turns remote access on.
    #[arg(skip)]
    pub public_url: Option<String>,
}

/// What the running server reads about remote access, built from the setting and the start-up keys.
#[derive(Debug, Clone)]
pub struct NetState {
    /// The saved setting.
    pub cfg: RemoteSettings,
    /// Who is trusted and what counts as home.
    pub policy: Policy,
    /// Remote access is on because a start-up key says so.
    pub forced: bool,
    /// Connections from away are allowed.
    pub on: bool,
    /// The address people use from away.
    pub public_url: String,
    /// Its host and port.
    pub public_host: String,
    /// The bit rate limit from away, 0 for none.
    pub cap_bits: u64,
    /// Names the limits, for telling cached streams apart; empty when there are none.
    pub cap_tag: String,
}

impl NetState {
    /// Builds the state. A list that can't be read counts as empty, which trusts less, never more.
    pub fn build(cfg: RemoteSettings, start: &RemoteConfig) -> NetState {
        let forced = start.remote_access == Some(true) || start.public_url.as_deref().is_some_and(|u| !u.is_empty());
        let trusted = format!("{},{}", cfg.trusted_proxies, start.trusted_proxies.as_deref().unwrap_or(""));
        let list = |what: &str, text: &str| {
            parse_nets(text).unwrap_or_else(|e| {
                tracing::warn!(target: "remote", err = %e, "could not read the {what}");
                Vec::new()
            })
        };
        let policy = Policy {
            trusted: list("trusted proxies", &trusted),
            home: list("home networks", &cfg.home_nets),
            away: list("away networks", &cfg.away_nets),
            local_v6: None,
        };
        let mut public_url = cfg.public_url.clone();
        if public_url.is_empty() {
            public_url = start.public_url.as_deref().unwrap_or("").trim_end_matches('/').to_string();
        }
        if public_url.is_empty() && cfg.https_mode == "acme" && !cfg.domain.is_empty() {
            public_url = format!("https://{}", cfg.domain);
            if cfg.external_port != 443 {
                public_url.push_str(&format!(":{}", cfg.external_port));
            }
        }
        let public_host = host_of(&public_url).map(|(_, h)| h.to_string()).unwrap_or_default();
        let cap_bits = parse_rate(&cfg.max_bitrate);
        let cap_tag = if cfg.max_height > 0 || cap_bits > 0 {
            format!("-cap{}-{}", cfg.max_height, cap_bits / 1000)
        } else {
            String::new()
        };
        NetState { on: cfg.enabled || forced, forced, policy, public_url, public_host, cap_bits, cap_tag, cfg }
    }

    /// The most a response to someone at `place` is sent at, in bits per second, for [`crate::throttle`]; 0 is no
    /// limit. At home there is none. Away, it is the limit plus a quarter: streams made to the limit can't go over it
    /// anyway, players need to get ahead of what they show, and a file asked for directly still can't be fetched
    /// faster than the owner allowed.
    pub fn send_rate(&self, place: Where) -> u64 {
        if place.at_home() || self.cap_bits == 0 { 0 } else { self.cap_bits.saturating_add(self.cap_bits / 4) }
    }

    /// What the encrypted port should be doing: off unless remote access is on and HTTPS chosen.
    /// `host` is the address the home port listens on ("" is every network card).
    pub fn https_config(&self, host: &str) -> HttpsConfig {
        let mode = match self.cfg.https_mode.as_str() {
            "acme" => HttpsMode::Acme,
            "cert" => HttpsMode::Cert,
            _ => HttpsMode::Off,
        };
        if !self.on || mode == HttpsMode::Off {
            return HttpsConfig::default();
        }
        HttpsConfig {
            mode,
            host: host.to_string(),
            port: self.cfg.https_port as u16,
            domain: self.cfg.domain.clone(),
            email: self.cfg.email.clone(),
            cert_file: self.cfg.cert_file.clone().into(),
            key_file: self.cfg.key_file.clone().into(),
        }
    }

    /// The ports to keep open on the router: only when remote access, HTTPS and port mapping are
    /// all on. The encrypted port is forwarded, as `external_port` outside.
    pub fn wants_port_mapping(&self) -> Option<(u16, u16)> {
        (self.on && self.cfg.port_mapping && self.cfg.https_mode != "off")
            .then_some((self.cfg.external_port as u16, self.cfg.https_port as u16))
    }
}
