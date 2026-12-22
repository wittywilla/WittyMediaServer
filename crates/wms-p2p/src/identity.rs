// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's key, and the IDs that name keys.
//!
//! A key is an Ed25519 key kept as its 32-byte seed. Its ID is the key's libp2p peer ID: the public key in the protocol
//! buffer libp2p wraps keys in, as an identity multihash, written in base58btc. Such an ID always starts `12D3KooW`.
//! The relay and the apps know keys by exactly this text.

use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};
use zeroize::Zeroize;

/// The length of a key's seed.
pub const SEED_LEN: usize = 32;

/// What comes before the public key in an ID: the identity multihash (code 0, 36 bytes long), then the key wrapped as
/// libp2p does (type Ed25519, 32 bytes long).
const PREFIX: [u8; 6] = [0x00, 0x24, 0x08, 0x01, 0x12, 0x20];

const ALPHABET: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

/// Text that can't be a key or an ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Invalid {
    /// Not a connection key.
    #[error("not a connection key")]
    Key,
    /// Not a connection ID.
    #[error("not a connection ID")]
    Id,
}

/// The secret half of a key. Never shown in a log, and wiped from memory when dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct Seed([u8; SEED_LEN]);

impl std::fmt::Debug for Seed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Seed(..)")
    }
}

impl Drop for Seed {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl Seed {
    /// A new random key.
    pub fn generate() -> Result<Seed, getrandom::Error> {
        let mut bytes = [0; SEED_LEN];
        getrandom::fill(&mut bytes)?;
        Ok(Seed(bytes))
    }

    /// The seed as it is kept: base64 text.
    pub fn text(&self) -> String {
        STANDARD.encode(self.0)
    }

    /// Reads what [`Seed::text`] wrote.
    pub fn parse(text: &str) -> Result<Seed, Invalid> {
        let bytes = STANDARD.decode(text.trim()).map_err(|_| Invalid::Key)?;
        Ok(Seed(bytes.try_into().map_err(|_| Invalid::Key)?))
    }

    /// The seed's own bytes.
    pub fn bytes(&self) -> &[u8; SEED_LEN] {
        &self.0
    }

    fn signing(&self) -> SigningKey {
        SigningKey::from_bytes(&self.0)
    }

    /// The key's public half.
    pub fn public(&self) -> [u8; 32] {
        self.signing().verifying_key().to_bytes()
    }

    /// The key's ID: what the other end dials or lists.
    pub fn id(&self) -> String {
        id_of(&self.public())
    }

    /// Signs a message with the key.
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.signing().sign(message).to_bytes()
    }
}

/// The ID of a public key.
pub fn id_of(public: &[u8; 32]) -> String {
    let mut bytes = PREFIX.to_vec();
    bytes.extend_from_slice(public);
    base58(&bytes)
}

/// Whether `text` can be a device's or a server's ID, and the ID in its usual spelling. Only Ed25519 IDs are accepted:
/// that is all this software makes, and they hold the whole public key.
pub fn check_id(text: &str) -> Result<String, Invalid> {
    public_of(text).map(|public| id_of(&public))
}

/// The public key an ID holds.
pub fn public_of(text: &str) -> Result<[u8; 32], Invalid> {
    let text = text.trim();
    if text.len() > 60 {
        return Err(Invalid::Id);
    }
    let bytes = unbase58(text).ok_or(Invalid::Id)?;
    match bytes.strip_prefix(&PREFIX) {
        Some(public) => public.try_into().map_err(|_| Invalid::Id),
        None => Err(Invalid::Id),
    }
}

/// The end of an ID, for logs and lists: enough to tell two apart.
pub fn short(id: &str) -> &str {
    id.get(id.len().saturating_sub(8)..).unwrap_or(id)
}

/// The key an invite has of its own, made from its secret. While the invite is open the server lists it with its own
/// relays, so a device that has never met the server can come through them to show the invite.
pub fn enrol_seed(secret: &str) -> Seed {
    Seed(Sha256::digest(format!("wittymedia relay enrol v1\n{secret}")).into())
}

/// The ID of [`enrol_seed`].
pub fn enrol_id(secret: &str) -> String {
    enrol_seed(secret).id()
}

/// The key a waiting code has of its own, made from its lookup key (never from the code). While the code waits the
/// server lists it with its own relays, so a device that has never met the server can come through them to show it.
pub fn join_enrol_seed(find: &[u8]) -> Seed {
    let mut sum = Sha256::new();
    sum.update(b"wittymedia relay join v1\n");
    sum.update(find);
    Seed(sum.finalize().into())
}

/// The ID of [`join_enrol_seed`].
pub fn join_enrol_id(find: &[u8]) -> String {
    join_enrol_seed(find).id()
}

/// What a device signs with its own key: that this enrol key, for this server, may put it on the list. A signature made
/// for one invite or one server is no use for another.
pub fn enrol_binding(server: &str, enrol: &str) -> Vec<u8> {
    format!("wittymedia enrol for v1\n{server}\n{enrol}").into_bytes()
}

/// Why an invite shown on behalf of another key was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the invite named a device it couldn't speak for")]
pub struct NotForThem;

/// Which key an enrol request puts on the list. A request shown by the connection `shown_by` lists that key itself,
/// unless it names `device`: then only the invite's own enrol key may show it, and only with the device's signature
/// (base64) over this server and that enrol key. `enrol_key` is the ID the invite or code stands for.
pub fn listed_key(
    device: &str,
    signature: &str,
    shown_by: &str,
    server: &str,
    enrol_key: Option<&str>,
) -> Result<String, NotForThem> {
    if device.is_empty() {
        return Ok(shown_by.to_owned());
    }
    if enrol_key != Some(shown_by) || device == shown_by {
        return Err(NotForThem);
    }
    let public = public_of(device).map_err(|_| NotForThem)?;
    let key = VerifyingKey::from_bytes(&public).map_err(|_| NotForThem)?;
    let bytes = STANDARD.decode(signature).map_err(|_| NotForThem)?;
    let signature = ed25519_dalek::Signature::from_slice(&bytes).map_err(|_| NotForThem)?;
    key.verify(&enrol_binding(server, shown_by), &signature).map_err(|_| NotForThem)?;
    Ok(id_of(&public))
}

fn base58(bytes: &[u8]) -> String {
    let zeros = bytes.iter().take_while(|b| **b == 0).count();
    // Big-endian digits, most significant first.
    let mut digits: Vec<u8> = Vec::with_capacity(bytes.len() * 138 / 100 + 1);
    for &byte in &bytes[zeros..] {
        let mut carry = u32::from(byte);
        for digit in digits.iter_mut().rev() {
            carry += u32::from(*digit) << 8;
            *digit = (carry % 58) as u8;
            carry /= 58;
        }
        while carry > 0 {
            digits.insert(0, (carry % 58) as u8);
            carry /= 58;
        }
    }
    let mut out = String::with_capacity(zeros + digits.len());
    out.extend(std::iter::repeat_n('1', zeros));
    out.extend(digits.into_iter().map(|d| char::from(ALPHABET[usize::from(d)])));
    out
}

fn unbase58(text: &str) -> Option<Vec<u8>> {
    let zeros = text.bytes().take_while(|b| *b == b'1').count();
    let mut bytes: Vec<u8> = Vec::with_capacity(text.len());
    for c in text.bytes().skip(zeros) {
        let mut carry = ALPHABET.iter().position(|a| *a == c)? as u32;
        for byte in bytes.iter_mut().rev() {
            carry += u32::from(*byte) * 58;
            *byte = (carry & 0xff) as u8;
            carry >>= 8;
        }
        while carry > 0 {
            bytes.insert(0, (carry & 0xff) as u8);
            carry >>= 8;
        }
    }
    let mut out = vec![0; zeros];
    out.extend(bytes);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 8032's first test key.
    const RFC_SEED: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
    const RFC_PUBLIC: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
    /// That key's libp2p peer ID, made by a separate implementation of the format.
    const RFC_ID: &str = "12D3KooWQK1wnefoLrcVHbbnf5tLzbopUd3K3bFAoJpA7YJgL5pV";

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap_or(0)).collect()
    }

    fn rfc() -> Seed {
        Seed(hex(RFC_SEED).try_into().unwrap_or([0; 32]))
    }

    #[test]
    fn a_seed_makes_the_key_the_standard_says() {
        assert_eq!(rfc().public().to_vec(), hex(RFC_PUBLIC));
    }

    #[test]
    fn an_id_is_a_libp2p_peer_id() {
        assert_eq!(rfc().id(), RFC_ID);
        assert_eq!(check_id(RFC_ID).as_deref(), Ok(RFC_ID));
        assert_eq!(public_of(RFC_ID).map(|p| p.to_vec()), Ok(hex(RFC_PUBLIC)));
        let made = Seed::generate().unwrap_or(rfc());
        assert!(made.id().starts_with("12D3KooW") && made.id().len() == 52, "{}", made.id());
    }

    #[test]
    fn a_seed_is_kept_as_text_and_read_back() {
        let seed = rfc();
        assert_eq!(Seed::parse(&seed.text()), Ok(seed.clone()));
        assert_eq!(Seed::parse(&format!(" {}\n", seed.text())), Ok(seed));
        assert_eq!(Seed::parse("AAAA"), Err(Invalid::Key));
        assert_eq!(Seed::parse("not base64!"), Err(Invalid::Key));
        assert_eq!(format!("{:?}", rfc()), "Seed(..)", "never in a log");
    }

    #[test]
    fn only_ed25519_ids_pass() {
        assert_eq!(check_id(""), Err(Invalid::Id));
        assert_eq!(check_id("hello"), Err(Invalid::Id));
        assert_eq!(check_id("0OIl"), Err(Invalid::Id), "letters base58 leaves out");
        // The ID of a key that isn't Ed25519 (libp2p's secp256k1 starts 16U7S...), and one cut short.
        assert_eq!(check_id("16Uiu2HAm6JqCZ1JJBjPhRR3TP8hCfTBLmWXRV2n2p7Mv1eJMTPDM"), Err(Invalid::Id));
        assert_eq!(check_id(&RFC_ID[..40]), Err(Invalid::Id));
        assert_eq!(check_id(&format!(" {RFC_ID} ")).as_deref(), Ok(RFC_ID), "spaces round it");
    }

    #[test]
    fn base58_keeps_leading_zeros() {
        for bytes in [vec![], vec![0], vec![0, 0, 1], vec![0, 255, 0], vec![1, 2, 3, 250, 251]] {
            assert_eq!(unbase58(&base58(&bytes)), Some(bytes));
        }
        assert_eq!(base58(&[0, 0, 1]), "112");
    }

    #[test]
    fn the_end_of_an_id_tells_two_apart() {
        assert_eq!(short(RFC_ID), "7YJgL5pV");
        assert_eq!(short("abc"), "abc");
    }

    #[test]
    fn an_invite_has_a_key_of_its_own() {
        let one = enrol_id("secret-one");
        assert_eq!(one, enrol_id("secret-one"));
        assert_ne!(one, enrol_id("secret-two"));
        assert!(check_id(&one).is_ok());
        assert_ne!(join_enrol_id(b"find"), join_enrol_id(b"fund"));
    }

    #[test]
    fn a_device_signs_for_the_invite_that_speaks_for_it() {
        let device = Seed::generate().unwrap_or(rfc());
        let (server, enrol) = (RFC_ID, enrol_id("an invite"));
        let signed = STANDARD.encode(device.sign(&enrol_binding(server, &enrol)));
        let ask = |device: &str, signed: &str, shown_by: &str, server: &str| {
            listed_key(device, signed, shown_by, server, Some(&enrol))
        };
        assert_eq!(ask(&device.id(), &signed, &enrol, server), Ok(device.id()));
        assert_eq!(
            ask("", "", &enrol, server).as_deref(),
            Ok(enrol.as_str()),
            "the key that shows it is the one listed"
        );
        assert_eq!(ask(&device.id(), &signed, &device.id(), server), Err(NotForThem), "not from its own key");
        assert_eq!(ask(&device.id(), &signed, &enrol, "another server"), Err(NotForThem), "for one server only");
        assert_eq!(ask(&device.id(), "", &enrol, server), Err(NotForThem), "unsigned");
        let other = STANDARD.encode(rfc().sign(&enrol_binding(server, &enrol)));
        assert_eq!(ask(&device.id(), &other, &enrol, server), Err(NotForThem), "signed by someone else");
        let stranger = listed_key(&device.id(), &signed, &enrol, server, None);
        assert_eq!(stranger, Err(NotForThem), "no invite is open under that key");
    }
}
