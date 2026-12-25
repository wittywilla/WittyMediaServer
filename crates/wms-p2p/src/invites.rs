// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an invitation holds: its secret, the ID it is kept by, and the link with it.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

use crate::codes::hex;

/// How long a link or a code works, in seconds.
pub const TTL: i64 = 15 * 60;
/// How many one account may have open at once.
pub const MAX_OPEN: usize = 16;
/// How many addresses a link holds: more would not fit a QR code a phone can read.
pub const MAX_LINK_ADDRS: usize = 6;
/// How many more answers the device an invite put on the list gets for it (its first answer may have been lost).
pub const MAX_RESHOWS: i64 = 3;
/// The shortest and longest secret a link may hold.
pub const SECRET_LEN: std::ops::RangeInclusive<usize> = 16..=64;

/// The ID an invite is kept by: what is derived from its secret. The secret itself is never kept.
pub fn secret_hash(secret: &str) -> String {
    hex(&Sha256::digest(format!("wittymedia p2p invite\n{secret}")))
}

/// `bytes` random bytes, as text that is safe in a link.
pub(crate) fn token(bytes: usize) -> Result<String, getrandom::Error> {
    let mut raw = vec![0_u8; bytes];
    getrandom::fill(&mut raw)?;
    Ok(URL_SAFE_NO_PAD.encode(raw))
}

/// A new secret: 128 bits, as text that is safe in a link.
pub(crate) fn new_secret() -> Result<String, getrandom::Error> {
    token(16)
}

/// An invite that was just made. Its secret is in the link, and nowhere else.
#[derive(Clone, PartialEq, Eq)]
pub struct Invite {
    /// What the link holds. Never logged, never kept.
    pub secret: String,
    /// The invite's own key, listed with the owner's relays while it is open.
    pub enrol_id: String,
    /// When it runs out, in Unix seconds.
    pub expires_at: i64,
    /// The account the device will be signed in as.
    pub account_id: i64,
}

impl std::fmt::Debug for Invite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Invite")
            .field("expires_at", &self.expires_at)
            .field("account_id", &self.account_id)
            .finish_non_exhaustive()
    }
}

impl Invite {
    /// The link: `wittymedia://p2p/<server ID>?s=<secret>&n=<name>&a=<address>...&w=<hash>...`. Browsers need the hash of
    /// each end's certificate as well (`w`), which `web`, the addresses for browsers, has.
    pub fn link(&self, server_id: &str, name: &str, addrs: &[String], web: &[String]) -> String {
        let mut link = format!("wittymedia://p2p/{server_id}?s={}", encode(&self.secret));
        if !name.is_empty() {
            link.push_str(&format!("&n={}", encode(name)));
        }
        for addr in addrs.iter().take(MAX_LINK_ADDRS) {
            link.push_str(&format!("&a={}", encode(addr)));
        }
        for hash in hashes(addrs.get(..MAX_LINK_ADDRS).unwrap_or(addrs), web) {
            link.push_str(&format!("&w={hash}"));
        }
        link
    }
}

/// The relay an address leads through.
fn relay_in(addr: &str) -> Option<&str> {
    addr.split_once("/p2p-circuit")?.0.rsplit_once("/p2p/").map(|(_, id)| id)
}

/// The certificate hashes of the ends that `addrs` name over QUIC, each once: the server's own as it is, a relay's after
/// the last eight characters of its ID and a dot.
fn hashes(addrs: &[String], web: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for addr in web {
        let relay = relay_in(addr);
        let Some(hash) = addr.split("/certhash/").nth(1).and_then(|rest| rest.split('/').next()) else { continue };
        if !addrs.iter().any(|a| a.contains("/quic-v1") && relay_in(a) == relay) {
            continue;
        }
        let said = match relay {
            None => hash.to_owned(),
            Some(id) => format!("{}.{hash}", id.get(id.len().saturating_sub(8)..).unwrap_or(id)),
        };
        if !out.contains(&said) {
            out.push(said);
        }
    }
    out
}

fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Picks the addresses worth the room in a QR code: ones the internet can reach first, then relayed ones; never this
/// computer's own. Three relayed ones always keep their place: when no direct way works they are all an app has left,
/// and the owner's own relays come first among them, each over QUIC for both IP families before TCP.
pub fn invite_addrs(addrs: &[String], own_relays: &[String]) -> Vec<String> {
    let (mut public, mut mine, mut others) = (Vec::new(), Vec::new(), Vec::new());
    let itself = |a: &&String| ["/ip4/127.", "/ip6/::1/"].iter().any(|own| a.starts_with(own));
    for addr in addrs.iter().filter(|a| !itself(a)) {
        if addr.contains("/p2p-circuit") {
            let relay = addr.split("/p2p/").nth(1).and_then(|r| r.split('/').next()).unwrap_or("");
            if own_relays.iter().any(|o| o == relay) {
                mine.push(addr.clone());
            } else {
                others.push(addr.clone());
            }
        } else {
            public.push(addr.clone());
        }
    }
    // A device that has only one family finds its own, and QUIC is what a straight connection is made from most often.
    let best = |a: &String| (a.contains("/tcp/"), a.starts_with("/ip6/"));
    // In the owner's order: the one they put first is named first.
    let place = |a: &String| own_relays.iter().position(|o| a.contains(o.as_str())).unwrap_or(usize::MAX);
    mine.sort_by_key(|a| (best(a), place(a)));
    others.sort_by_key(best);
    mine.extend(others);
    let keep = MAX_LINK_ADDRS - mine.len().min(3);
    public.truncate(keep);
    public.extend(mine);
    public.truncate(MAX_LINK_ADDRS);
    public
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_derived_id_is_kept() {
        let secret = new_secret().expect("random");
        let hash = secret_hash(&secret);
        assert_eq!(hash.len(), 64);
        assert!(!hash.contains(&secret) && hash != secret);
        assert_ne!(secret_hash("a-secret-of-some-length"), secret_hash("a-secret-of-some-lengtH"));
        assert!(SECRET_LEN.contains(&secret.len()), "{secret}");
        assert_ne!(secret, new_secret().expect("random"));
    }

    #[test]
    fn a_link_holds_the_server_the_secret_the_name_and_addresses() {
        let invite = Invite { secret: "abc_DEF-123".into(), enrol_id: String::new(), expires_at: 0, account_id: 1 };
        let link = invite.link("12D3KooWx", "Home & Away", &["/ip4/8.8.8.8/tcp/24000".into()], &[]);
        assert_eq!(
            link,
            "wittymedia://p2p/12D3KooWx?s=abc_DEF-123&n=Home%20%26%20Away&a=%2Fip4%2F8.8.8.8%2Ftcp%2F24000"
        );
        assert!(!format!("{invite:?}").contains("abc_DEF"), "never in a log");
        assert_eq!(invite.link("x", "", &[], &[]), "wittymedia://p2p/x?s=abc_DEF-123");
    }

    #[test]
    fn a_link_holds_what_browsers_need_of_the_ends_it_names() {
        let s = |a: &str| a.to_owned();
        let addrs = [
            s("/ip4/8.8.8.8/udp/443/quic-v1"),
            s("/ip4/9.9.9.9/udp/443/quic-v1/p2p/12D3KooWrelay111/p2p-circuit/p2p/12D3KooWx"),
            s("/ip4/7.7.7.7/tcp/443/p2p/12D3KooWrelay222/p2p-circuit/p2p/12D3KooWx"),
        ];
        let web = [
            s("/ip4/8.8.8.8/udp/443/webrtc-direct/certhash/uAAA/p2p/12D3KooWx"),
            s("/ip4/10.0.0.8/udp/443/webrtc-direct/certhash/uAAA/p2p/12D3KooWx"),
            s("/ip4/9.9.9.9/udp/443/webrtc-direct/certhash/uBBB/p2p/12D3KooWrelay111/p2p-circuit/p2p/12D3KooWx"),
            s("/ip4/7.7.7.7/udp/443/webrtc-direct/certhash/uCCC/p2p/12D3KooWrelay222/p2p-circuit/p2p/12D3KooWx"),
        ];
        assert_eq!(hashes(&addrs, &web), ["uAAA", "relay111.uBBB"]);
    }

    #[test]
    fn a_qr_code_gets_public_addresses_then_the_owners_relays() {
        let s = |a: &str| a.to_owned();
        let many: Vec<String> = (1..=9).map(|n| format!("/ip4/8.8.8.{n}/tcp/1")).collect();
        let mut all = vec![s("/ip4/127.0.0.1/tcp/1"), s("/ip6/::1/tcp/1")];
        all.extend(many.clone());
        all.push(s("/ip4/9.9.9.9/tcp/1/p2p/OTHER/p2p-circuit"));
        all.push(s("/ip4/7.7.7.7/tcp/1/p2p/MINE/p2p-circuit"));
        let picked = invite_addrs(&all, &[s("MINE")]);
        assert_eq!(picked.len(), MAX_LINK_ADDRS);
        assert!(picked.iter().all(|a| !a.contains("127.0.0.1") && !a.contains("::1")));
        assert_eq!(
            &picked[4..],
            [s("/ip4/7.7.7.7/tcp/1/p2p/MINE/p2p-circuit"), s("/ip4/9.9.9.9/tcp/1/p2p/OTHER/p2p-circuit")]
        );
        assert_eq!(&picked[..4], &many[..4]);
        assert_eq!(invite_addrs(&[], &[]), Vec::<String>::new());
    }
}
