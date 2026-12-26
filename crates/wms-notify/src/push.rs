// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reaching devices that sleep: Web Push (RFC 8030), each message encrypted for its device alone (RFC 8291) and signed
//! with this server's key (RFC 8292). Nobody between can read one. UnifiedPush carries the same.

use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::Duration,
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use http::{StatusCode, Uri};
use ring::{
    aead, agreement, hkdf,
    rand::{SecureRandom, SystemRandom},
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use tokio::sync::{Semaphore, mpsc};
use wms_db::rusqlite::OptionalExtension;
use wms_net::{AddressFilter, Client, Options, Request};

use crate::{Device, Error, Notifications, PushAddress, PushKind, Told};

/// How many changes wait to be sent on. What a full queue drops, the device finds when it next asks.
const QUEUE_SIZE: usize = 256;
/// How many messages are on their way at once.
const AT_ONCE: usize = 8;
/// How long a push service has for its answer.
const TIMEOUT: Duration = Duration::from_secs(20);
/// How long a push service keeps a message for a device that is off.
const KEPT: i64 = 24 * 60 * 60;
/// The longest text in one message: 4,096 bytes with everything around it, which every push service takes.
pub const MAX_TEXT: usize = 3_900;
/// Where the server's key is kept.
const KEY: &str = "notify-push-key";
/// Whom a push service can turn to about what this server sends.
const CONTACT: &str = "https://github.com/wittywilla/WittyMediaServer";

/// One message, before it is encrypted.
#[derive(Debug, Clone)]
pub struct Message {
    /// What the device reads.
    pub text: Vec<u8>,
    /// Those with the same word replace each other while the device is off.
    pub topic: Option<i64>,
    /// When it means nothing any more, in Unix seconds, or 0.
    pub expires: i64,
    /// Whether it is worth waking the device for.
    pub loud: bool,
}

/// What a message is made of, or nothing when this device isn't to be sent one.
pub type Made = Pin<Box<dyn Future<Output = Option<Message>> + Send>>;

/// Makes the message for one sign-in's device: it knows what its person may see and how it is said.
pub type Maker = Arc<dyn Fn(i64, Device, Told) -> Made + Send + Sync>;

struct Inner {
    notes: Notifications,
    maker: OnceLock<Maker>,
    client: OnceLock<Client>,
    key: tokio::sync::OnceCell<Arc<ServerKey>>,
    queue: mpsc::Sender<Told>,
    waiting: Mutex<Option<mpsc::Receiver<Told>>>,
}

/// Sends to devices that sleep. Cloning it is cheap.
#[derive(Clone)]
pub struct Push {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Push {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Push").finish_non_exhaustive()
    }
}

struct ServerKey {
    pair: EcdsaKeyPair,
    public: String,
}

fn broken<E>(_: E) -> Error {
    Error::Delivery("a message could not be encrypted".into())
}

/// Says what's wrong with a push address, if anything.
pub fn check_push(p: &PushAddress) -> Result<(), Error> {
    endpoint(p.endpoint.expose())?;
    keys(p).map(|_| ())
}

fn endpoint(text: &str) -> Result<Uri, Error> {
    let wrong = || Error::bad("the push address must be one on the internet that starts with https://");
    let uri: Uri = text.parse().map_err(|_| wrong())?;
    let authority = uri.authority().ok_or_else(wrong)?;
    if uri.scheme_str() != Some("https") || authority.host().is_empty() || authority.as_str().contains('@') {
        return Err(wrong());
    }
    let host = authority.host().trim_start_matches('[').trim_end_matches(']');
    if host.parse().is_ok_and(|ip| !wms_net::is_public(ip)) {
        return Err(wrong());
    }
    Ok(uri)
}

/// The device's public key and secret.
fn keys(p: &PushAddress) -> Result<(Vec<u8>, Vec<u8>), Error> {
    let read = |text: &str| URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).ok();
    match (read(&p.p256dh), read(p.auth.expose())) {
        (Some(key), Some(auth)) if key.len() == 65 && key[0] == 4 && auth.len() == 16 => Ok((key, auth)),
        _ => Err(Error::bad("the device's push keys can't be used")),
    }
}

struct Length(usize);

impl hkdf::KeyType for Length {
    fn len(&self) -> usize {
        self.0
    }
}

fn expand(prk: &hkdf::Prk, info: &[&[u8]], out: &mut [u8]) -> Result<(), Error> {
    prk.expand(info, Length(out.len())).map_err(broken)?.fill(out).map_err(broken)
}

/// Encrypts a message for one device: RFC 8291 over the one record of RFC 8188.
fn encrypt(text: &[u8], p: &PushAddress) -> Result<Vec<u8>, Error> {
    let (theirs, auth) = keys(p)?;
    let rng = SystemRandom::new();
    let ours = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).map_err(broken)?;
    let public = ours.compute_public_key().map_err(broken)?;
    let public = public.as_ref();
    let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, &theirs);
    let shared = agreement::agree_ephemeral(ours, &peer, <[u8]>::to_vec).map_err(broken)?;
    let mut input = [0; 32];
    let first = hkdf::Salt::new(hkdf::HKDF_SHA256, &auth).extract(&shared);
    expand(&first, &[b"WebPush: info\0", &theirs, public], &mut input)?;
    let mut salt = [0; 16];
    rng.fill(&mut salt).map_err(broken)?;
    let second = hkdf::Salt::new(hkdf::HKDF_SHA256, &salt).extract(&input);
    let (mut key, mut nonce) = ([0; 16], [0; aead::NONCE_LEN]);
    expand(&second, &[b"Content-Encoding: aes128gcm\0"], &mut key)?;
    expand(&second, &[b"Content-Encoding: nonce\0"], &mut nonce)?;
    let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &key).map_err(broken)?);
    let mut sealed = [text, &[2]].concat();
    let nonce = aead::Nonce::assume_unique_for_key(nonce);
    key.seal_in_place_append_tag(nonce, aead::Aad::empty(), &mut sealed).map_err(broken)?;
    let mut out = salt.to_vec();
    out.extend(4096_u32.to_be_bytes());
    out.push(65);
    out.extend(public);
    out.extend(sealed);
    Ok(out)
}

/// What a push service said, when it wasn't yes.
enum Refused {
    /// The device isn't there any more.
    Gone,
    /// Later may work, after so long.
    Later(Option<Duration>),
    /// It won't work.
    No(String),
}

impl Push {
    /// Makes the sender. Nothing is sent until there is a [`Maker`].
    pub(crate) fn new(notes: Notifications) -> Push {
        let (queue, waiting) = mpsc::channel(QUEUE_SIZE);
        Push {
            inner: Arc::new(Inner {
                notes,
                maker: OnceLock::new(),
                client: OnceLock::new(),
                key: tokio::sync::OnceCell::new(),
                queue,
                waiting: Mutex::new(Some(waiting)),
            }),
        }
    }

    /// Sets who makes the messages. The first one stays.
    pub fn set_maker(&self, maker: Maker) {
        let _ = self.inner.maker.set(maker);
    }

    pub(crate) fn enqueue(&self, told: Told) {
        if self.inner.queue.try_send(told).is_err() {
            tracing::warn!(cat = "notify", "too many notifications to send to devices at once; one was left out");
        }
    }

    /// The server's public key, base64url. Made the first time it is asked for.
    pub async fn public_key(&self) -> Result<String, Error> {
        Ok(self.key().await?.public.clone())
    }

    async fn key(&self) -> Result<Arc<ServerKey>, Error> {
        let make = async {
            let db = &self.inner.notes.db;
            let kept: String = db
                .write(|tx| -> Result<String, Error> {
                    let sql = "SELECT value FROM settings WHERE key = ?1";
                    if let Some(kept) = tx.query_row(sql, [KEY], |r| r.get(0)).optional()? {
                        return Ok(kept);
                    }
                    let made = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
                        .map_err(broken)?;
                    let made = URL_SAFE_NO_PAD.encode(made.as_ref());
                    tx.execute("INSERT INTO settings (key, value) VALUES (?1, ?2)", [KEY, &made])?;
                    Ok(made)
                })
                .await?;
            let wrong = || Error::Delivery("the server's key for push messages can't be read".into());
            let bytes = URL_SAFE_NO_PAD.decode(kept).map_err(|_| wrong())?;
            let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &bytes, &SystemRandom::new())
                .map_err(|_| wrong())?;
            let public = URL_SAFE_NO_PAD.encode(pair.public_key().as_ref());
            Ok::<_, Error>(Arc::new(ServerKey { pair, public }))
        };
        self.inner.key.get_or_try_init(|| make).await.cloned()
    }

    /// The web client: the internet only, whatever address a device gives, and no redirects.
    fn client(&self) -> Result<&Client, Error> {
        if let Some(c) = self.inner.client.get() {
            return Ok(c);
        }
        let mut options = Options::new("WittyMediaServer-notify");
        options.connect_timeout = TIMEOUT;
        options.read_timeout = TIMEOUT;
        options.address_filter = Some(AddressFilter::new(wms_net::is_public));
        let made = Client::new(options)
            .map_err(|e| Error::Delivery(format!("secure connections could not be set up: {e}")))?;
        Ok(self.inner.client.get_or_init(|| made))
    }

    /// Sends on what's queued until `stop` is ready.
    pub(crate) async fn run(&self) {
        let taken = self.inner.waiting.lock().unwrap_or_else(PoisonError::into_inner).take();
        let Some(mut queue) = taken else { return };
        let room = Arc::new(Semaphore::new(AT_ONCE));
        while let Some(told) = queue.recv().await {
            let Some(maker) = self.inner.maker.get() else { continue };
            let Ok(devices) = self.inner.notes.reachable(told.uid).await else { continue };
            for (session, device) in devices {
                let Some(address) = device.push.clone() else { continue };
                // A browser must show something for each message, so it isn't sent one that only takes away.
                if address.kind == PushKind::Web && told.note.is_none() {
                    continue;
                }
                let Some(message) = maker(session, device, told.clone()).await else { continue };
                let Ok(place) = Arc::clone(&room).acquire_owned().await else { return };
                let this = self.clone();
                tokio::spawn(async move {
                    let _place = place;
                    if let Err(error) = this.deliver(session, &address, &message).await {
                        tracing::warn!(cat = "notify", session, %error, "a device couldn't be sent a notification");
                    }
                });
            }
        }
    }

    /// Sends one message, and tries again twice when the service asks for it. An address that is gone is forgotten.
    pub async fn deliver(&self, session: i64, p: &PushAddress, message: &Message) -> Result<(), Error> {
        let mut waits = [Duration::from_secs(5), Duration::from_secs(60)].into_iter();
        loop {
            let sent = match tokio::time::timeout(TIMEOUT, self.post(p, message)).await {
                Ok(sent) => sent?,
                Err(_) => Err(Refused::Later(None)),
            };
            match (sent, waits.next()) {
                (Ok(()), _) => return Ok(()),
                (Err(Refused::Gone), _) => {
                    let endpoint = p.endpoint.clone();
                    let forget = move |d: &mut Device| {
                        if d.push.as_ref().is_some_and(|now| now.endpoint.expose() == endpoint.expose()) {
                            d.push = None;
                        }
                    };
                    self.inner.notes.change_device(session, forget).await?;
                    return Err(Error::Delivery("the push service says this device is gone".into()));
                }
                (Err(Refused::No(why)), _) => return Err(Error::Delivery(why)),
                (Err(Refused::Later(_)), None) => {
                    return Err(Error::Delivery("the push service can't take it now".into()));
                }
                (Err(Refused::Later(asked)), Some(wait)) => {
                    tokio::time::sleep(asked.unwrap_or(wait).clamp(wait, Duration::from_secs(600))).await;
                }
            }
        }
    }

    async fn post(&self, p: &PushAddress, message: &Message) -> Result<Result<(), Refused>, Error> {
        if message.text.len() > MAX_TEXT {
            return Err(Error::Delivery("a message for a device was too long".into()));
        }
        let uri = endpoint(p.endpoint.expose())?;
        let now = (self.inner.notes.clock)();
        let left = if message.expires > 0 { (message.expires - now).clamp(0, KEPT) } else { KEPT };
        let key = self.key().await?;
        let authority = uri.authority().map(ToString::to_string).unwrap_or_default();
        let claims = serde_json::json!({"aud": format!("https://{authority}"), "exp": now + 12 * 3600, "sub": CONTACT});
        let part = |v: &serde_json::Value| URL_SAFE_NO_PAD.encode(v.to_string());
        let signed = format!("{}.{}", part(&serde_json::json!({"typ": "JWT", "alg": "ES256"})), part(&claims));
        let signature = key.pair.sign(&SystemRandom::new(), signed.as_bytes()).map_err(broken)?;
        let token = format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature.as_ref()));
        let mut request = Request::post(uri, encrypt(&message.text, p)?)
            .header("Content-Type", "application/octet-stream")
            .header("Content-Encoding", "aes128gcm")
            .header("TTL", &left.to_string())
            .header("Urgency", if message.loud { "high" } else { "low" })
            .header("Authorization", &format!("vapid t={token}, k={}", key.public));
        if let Some(topic) = message.topic {
            request = request.header("Topic", &format!("n{topic}"));
        }
        // An error never carries the address, whose path is the device's own.
        let answer = match self.client()?.send(request).await {
            Ok(answer) => answer,
            Err(wms_net::Error::AddressRefused) => {
                return Ok(Err(Refused::No("the push address isn't on the internet".into())));
            }
            Err(_) => return Ok(Err(Refused::Later(None))),
        };
        Ok(match answer.status() {
            s if s.is_success() => Ok(()),
            StatusCode::NOT_FOUND | StatusCode::GONE => Err(Refused::Gone),
            s if s == StatusCode::TOO_MANY_REQUESTS || s.is_server_error() => {
                Err(Refused::Later(answer.header("Retry-After").and_then(|v| v.parse().ok()).map(Duration::from_secs)))
            }
            s => Err(Refused::No(format!("the push service answered {}", s.as_u16()))),
        })
    }
}

#[cfg(test)]
mod tests {
    use witty_client_api::Secret;

    use super::*;

    fn address(endpoint: &str) -> PushAddress {
        // The keys of the example in RFC 8291, section 5.
        PushAddress {
            kind: PushKind::Web,
            endpoint: Secret::new(endpoint),
            p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4".into(),
            auth: Secret::new("BTBZMqHH6r4Tts7J_aSIgg"),
        }
    }

    #[test]
    fn only_addresses_on_the_internet_are_taken() {
        assert!(check_push(&address("https://push.example.net/send/abc")).is_ok());
        for bad in [
            "http://push.example.net/x",
            "https://192.168.1.4/x",
            "https://127.0.0.1:9797/x",
            "https://[::1]/x",
            "https://[fd00::1]/x",
            "https://169.254.169.254/x",
            "https://a@push.example.net/x",
            "push.example.net/x",
        ] {
            assert!(check_push(&address(bad)).is_err(), "{bad}");
        }
        let mut short = address("https://push.example.net/x");
        short.auth = Secret::new("AAAA");
        assert!(check_push(&short).is_err());
    }

    /// Printed for a check with another program that has the private key of the RFC's example.
    #[test]
    fn a_message_is_one_record_for_one_device() {
        let sealed = encrypt(b"When I grow up, I want to be a watermelon", &address("https://push.example.net/x"));
        let sealed = sealed.expect("sealed");
        assert_eq!((sealed.len(), &sealed[16..21]), (16 + 4 + 1 + 65 + 41 + 1 + 16, &[0, 0, 16, 0, 65][..]));
        println!("sealed {}", URL_SAFE_NO_PAD.encode(sealed));
    }
}
