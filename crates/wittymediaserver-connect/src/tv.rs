// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Setting up a TV from a phone or a computer on the same network. The TV shows a code (see [`crate::joiner`]); the
//! phone looks for TVs that show one, and both agree on a key from the code with SPAKE2, so a wrong code is one guess
//! and teaches nothing. Then both show the same picture and four digits, the person compares them, and only then does
//! the phone hand over the invitation. The TV asks for a yes on its remote before it uses it.
//!
//! What the picture and digits are made of was fixed by both ends before either saw the other's part, so somebody in
//! between who read the code off the screen can't make them match.

use std::{collections::HashSet, io, time::Duration};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use futures::{AsyncReadExt as _, AsyncWriteExt as _, StreamExt as _, stream::FuturesUnordered};
use hmac::{Hmac, KeyInit, Mac};
use libp2p::{Multiaddr, PeerId, StreamProtocol, identity::Keypair};
use libp2p_stream::Stream;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use subtle::ConstantTimeEq;
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt},
    sync::mpsc,
    time::{Instant, sleep, timeout},
};
use wms_p2p::{Layers, codes};

use crate::{
    frame::{SMALL, read_message, write_message},
    joiner::JoinEvent,
    node::{Handle, Node, NodeConfig, ip_of, public_ip, spoken},
};

/// The protocol a TV that shows a code speaks to whoever sets it up.
pub const PROTO_TV: &str = "/wittymedia/tv/1.0.0";

/// How many exchanges one code takes, right or wrong. After them the code works only when it is typed into a server.
pub const MOST_TRIES: u32 = 10;

/// The most the exchange of keys may take: no person is waited for.
const TALK: Duration = Duration::from_secs(15);

/// How long a person has to compare the pictures, and then to press OK on the TV.
const PERSON: Duration = Duration::from_secs(120);

/// How long a phone looks for the TV that shows the code.
const LOOK: Duration = Duration::from_secs(12);

/// The most TVs one typed code is tried on.
const MOST_TVS: usize = 32;

/// The most an invitation's message may hold: a file of 128 KiB in base64, and a little.
const GIFT: usize = 200 << 10;

/// What both screens show one of. Easy to tell apart, and to say aloud. Apps draw them and translate the words.
pub const PICTURES: [&str; 64] = [
    "anchor",
    "apple",
    "balloon",
    "banana",
    "bell",
    "bicycle",
    "bird",
    "boat",
    "book",
    "bread",
    "bridge",
    "butterfly",
    "cactus",
    "cake",
    "camera",
    "candle",
    "car",
    "carrot",
    "castle",
    "cat",
    "chair",
    "cherry",
    "clock",
    "cloud",
    "crown",
    "cup",
    "dog",
    "drum",
    "elephant",
    "feather",
    "fish",
    "flag",
    "flower",
    "guitar",
    "hammer",
    "hat",
    "heart",
    "horse",
    "house",
    "key",
    "ladder",
    "lamp",
    "leaf",
    "lemon",
    "lion",
    "moon",
    "mountain",
    "mushroom",
    "owl",
    "pencil",
    "penguin",
    "pineapple",
    "plane",
    "rainbow",
    "ring",
    "robot",
    "rocket",
    "scissors",
    "snail",
    "star",
    "sun",
    "train",
    "tree",
    "umbrella",
];

/// What a phone hands a TV.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Gift {
    /// A `.wittyrelay` file, base64. The app reads it with the file's own reader, which checks its signature.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub file: String,
    /// The password of a locked one, typed on the phone: the TV's app opens the file with it, and shows it to nobody.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub password: String,
    /// Or, for a server used at home only: its address on this network,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub address: String,
    /// a code that signs a device in there, once,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub code: String,
    /// and its name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub server: String,
}

/// Without what is secret in it.
impl std::fmt::Debug for Gift {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gift").field("file", &self.file.len()).field("address", &self.address).finish_non_exhaustive()
    }
}

impl Gift {
    fn is_one(&self) -> bool {
        self.file.is_empty() != (self.address.is_empty() || self.code.is_empty())
            && (self.password.is_empty() || !self.file.is_empty())
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Hello {
    v: u32,
    spake: String,
    fixed: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Answer {
    /// Empty when all is well.
    no: String,
    spake: String,
    fixed: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Shown {
    no: String,
    proof: String,
    random: String,
    name: String,
    platform: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Handed {
    gift: Option<Gift>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Taken {
    ok: bool,
}

/// What both screens show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compare {
    /// One of [`PICTURES`].
    pub picture: &'static str,
    /// Four digits.
    pub digits: String,
}

fn hash(label: &str, parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for part in [b"wittymedia tv 1".as_slice(), label.as_bytes()].iter().chain(parts) {
        h.update((part.len() as u32).to_be_bytes());
        h.update(part);
    }
    h.finalize().into()
}

fn mac(key: &[u8], label: &str, parts: &[&[u8]]) -> [u8; 32] {
    let Ok(mut m) = <Hmac<Sha256> as KeyInit>::new_from_slice(key) else { return [0; 32] };
    m.update(&hash(label, parts));
    m.finalize().into_bytes().into()
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.ct_eq(b).into()
}

/// One end of an exchange, until it knows the other's part.
struct Half {
    phone: bool,
    state: Spake2<Ed25519Group>,
    said: Vec<u8>,
    random: [u8; 32],
    phone_id: Vec<u8>,
    tv_id: Vec<u8>,
}

/// An exchange whose other half came: the key, bound to both ends' proven IDs.
struct Whole {
    key: Vec<u8>,
    phone_proof: [u8; 32],
    tv_proof: [u8; 32],
    random: [u8; 32],
    their_fixed: Vec<u8>,
    phone: bool,
    ids: [Vec<u8>; 2],
}

fn role(phone: bool) -> &'static str {
    if phone { "phone" } else { "tv" }
}

impl Half {
    fn new(phone: bool, code: &str, phone_id: &PeerId, tv_id: &PeerId) -> io::Result<Half> {
        let (phone_id, tv_id) = (phone_id.to_bytes(), tv_id.to_bytes());
        let (a, b) = (hash("phone", &[&phone_id]), hash("tv", &[&tv_id]));
        let (a, b, password) = (Identity::new(&a), Identity::new(&b), Password::new(code.as_bytes()));
        let (state, said) = if phone {
            Spake2::<Ed25519Group>::start_a(&password, &a, &b)
        } else {
            Spake2::<Ed25519Group>::start_b(&password, &a, &b)
        };
        let mut random = [0_u8; 32];
        getrandom::fill(&mut random).map_err(|e| io::Error::other(e.to_string()))?;
        Ok(Half { phone, state, said, random, phone_id, tv_id })
    }

    /// What fixes this end's random number before the other end's is seen.
    fn fixed(&self) -> [u8; 32] {
        hash("fixed", &[role(self.phone).as_bytes(), &self.random])
    }

    fn with(self, theirs: &[u8], their_fixed: Vec<u8>) -> Option<Whole> {
        let mine = self.fixed();
        let key = self.state.finish(theirs).ok()?;
        let (phone, tv) = if self.phone { (self.said.as_slice(), theirs) } else { (theirs, self.said.as_slice()) };
        let (fixed_phone, fixed_tv): (&[u8], &[u8]) =
            if self.phone { (&mine, &their_fixed) } else { (&their_fixed, &mine) };
        let proof = |who: &str| {
            mac(&key, "proof", &[who.as_bytes(), phone, tv, fixed_phone, fixed_tv, &self.phone_id, &self.tv_id])
        };
        Some(Whole {
            phone_proof: proof("phone"),
            tv_proof: proof("tv"),
            random: self.random,
            their_fixed,
            phone: self.phone,
            ids: [self.phone_id, self.tv_id],
            key,
        })
    }
}

impl Whole {
    /// Checks the other end's proof and random number, and says what to show.
    fn check(&self, proof: &str, random: &str) -> Option<Compare> {
        let (proof, random) = (STANDARD.decode(proof).ok()?, STANDARD.decode(random).ok()?);
        let want = if self.phone { &self.tv_proof } else { &self.phone_proof };
        let fixed = hash("fixed", &[role(!self.phone).as_bytes(), &random]);
        if !same(&proof, want) || !same(&fixed, &self.their_fixed) {
            return None;
        }
        let (phone, tv): (&[u8], &[u8]) = if self.phone { (&self.random, &random) } else { (&random, &self.random) };
        let bytes = mac(&self.key, "compare", &[phone, tv, &self.ids[0], &self.ids[1]]);
        let number = u32::from_be_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]) % 10_000;
        Some(Compare { picture: PICTURES[usize::from(bytes[0]) % PICTURES.len()], digits: format!("{number:04}") })
    }
}

// ---------------------------------------------------------------- the TV

/// Whoever set this TV up, and what to show.
struct Phone {
    stream: Stream,
    compare: Compare,
}

async fn greet(handle: &Handle, code: &str, me: (&str, &str), peer: PeerId, mut stream: Stream) -> io::Result<Phone> {
    let hello: Hello = read_message(&mut stream, SMALL).await?;
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "not a phone of ours");
    if hello.v != 1 {
        return Err(bad());
    }
    let half = Half::new(false, code, &peer, &handle.peer_id)?;
    let answer = Answer { no: String::new(), spake: STANDARD.encode(&half.said), fixed: STANDARD.encode(half.fixed()) };
    let theirs = STANDARD.decode(&hello.spake).map_err(|_| bad())?;
    let fixed = STANDARD.decode(&hello.fixed).map_err(|_| bad())?;
    let whole = half.with(&theirs, fixed).ok_or_else(bad)?;
    write_message(&mut stream, &answer, SMALL).await?;
    // The phone proves first that it knows the code.
    let shown: Shown = read_message(&mut stream, SMALL).await?;
    let Some(compare) = whole.check(&shown.proof, &shown.random) else {
        let no = Shown { no: "wrong".into(), ..Shown::default() };
        write_message(&mut stream, &no, SMALL).await?;
        linger(&mut stream).await;
        return Err(bad());
    };
    let mine = Shown {
        no: String::new(),
        proof: STANDARD.encode(whole.tv_proof),
        random: STANDARD.encode(whole.random),
        name: me.0.to_owned(),
        platform: me.1.to_owned(),
    };
    write_message(&mut stream, &mine, SMALL).await?;
    Ok(Phone { stream, compare })
}

/// Closes this end and waits a moment for the other to have read what was said.
async fn linger(stream: &mut Stream) {
    let _ = stream.close().await;
    let mut rest = [0_u8; 1];
    let _ = timeout(Duration::from_secs(3), stream.read(&mut rest)).await;
}

async fn turn_away(mut stream: Stream, why: &'static str) {
    let no = Answer { no: why.into(), ..Answer::default() };
    let _ = timeout(TALK, async {
        write_message(&mut stream, &no, SMALL).await?;
        linger(&mut stream).await;
        io::Result::Ok(())
    })
    .await;
}

/// Serves phones nearby while the code is on the screen, one at a time. `say` gets what the app is to show, `answers`
/// the person's yes or no to what was handed over. Ends when it was a yes.
pub async fn serve(
    handle: &Handle,
    code: &str,
    me: (&str, &str),
    say: &mpsc::UnboundedSender<JoinEvent>,
    answers: &mut mpsc::UnboundedReceiver<bool>,
) {
    let Ok(mut incoming) = handle.control.clone().accept(StreamProtocol::new(PROTO_TV)) else {
        return std::future::pending().await;
    };
    let mut left = MOST_TRIES;
    while let Some((peer, stream)) = incoming.next().await {
        if left == 0 {
            tokio::spawn(turn_away(stream, "closed"));
            continue;
        }
        // Counted before the TV says anything that depends on the code, so hanging up early is a try too.
        left -= 1;
        let greeted = timeout(TALK, greet(handle, code, me, peer, stream)).await;
        let Ok(Ok(mut phone)) = greeted else {
            if left == 0 {
                let _ = say.send(JoinEvent::NearbyOff {});
            }
            continue;
        };
        let _ = say.send(JoinEvent::Compare {
            picture: phone.compare.picture.to_owned(),
            digits: phone.compare.digits.clone(),
        });
        let done = {
            let person = hand_over(&mut phone.stream, say, answers);
            let mut person = std::pin::pin!(person);
            loop {
                tokio::select! {
                    done = &mut person => break done,
                    Some((_, other)) = incoming.next() => { tokio::spawn(turn_away(other, "busy")); }
                }
            }
        };
        if done {
            return;
        }
        let _ = say.send(JoinEvent::Stopped {});
    }
    std::future::pending().await
}

/// From the pictures on both screens to the person's answer on the TV. True when it was a yes.
async fn hand_over(
    stream: &mut Stream,
    say: &mpsc::UnboundedSender<JoinEvent>,
    answers: &mut mpsc::UnboundedReceiver<bool>,
) -> bool {
    let handed = timeout(PERSON, read_message::<_, Handed>(stream, GIFT)).await;
    let Some(gift) = handed.ok().and_then(Result::ok).and_then(|h| h.gift).filter(Gift::is_one) else { return false };
    // An answer to something earlier isn't one to this.
    while answers.try_recv().is_ok() {}
    let _ = say.send(JoinEvent::Offered { gift });
    let ok = timeout(PERSON, answers.recv()).await.ok().flatten().unwrap_or(false);
    let _ = write_message(stream, &Taken { ok }, SMALL).await;
    linger(stream).await;
    ok
}

/// What the TV's QR code holds: the code, and where the TV is on this network.
pub fn link(tv: &PeerId, code: &str, addrs: &[Multiaddr]) -> String {
    let mut out = format!("wittymedia://tv/{tv}?code={}", codes::clean(code).unwrap_or_default());
    for a in addrs.iter().take(MOST_ADDRS) {
        out.push_str("&a=");
        out.push_str(&a.to_string());
    }
    out
}

const MOST_ADDRS: usize = 4;

/// Reads a TV's QR code: its ID, the clean code, and its addresses.
pub fn read_link(text: &str) -> Option<(PeerId, String, Vec<Multiaddr>)> {
    let (id, query) = text.trim().strip_prefix("wittymedia://tv/")?.split_once('?')?;
    let parts = || query.split('&').filter_map(|p| p.split_once('='));
    let code = parts().find(|(k, _)| *k == "code").and_then(|(_, v)| codes::clean(v))?;
    let addrs = parts().filter(|(k, _)| *k == "a").filter_map(|(_, v)| v.parse().ok()).take(MOST_ADDRS).collect();
    Some((id.parse().ok()?, code, addrs))
}

/// Addresses on a network at home, and no others: what a stranger wrote never leads a phone elsewhere.
pub fn at_home(addrs: impl IntoIterator<Item = Multiaddr>, local: bool) -> Vec<Multiaddr> {
    addrs
        .into_iter()
        .filter(|a| {
            spoken(a) && ip_of(a).is_some_and(|ip| if local { true } else { !ip.is_loopback() && !public_ip(ip) })
        })
        .take(MOST_ADDRS * 2)
        .collect()
}

// ---------------------------------------------------------------- the phone

/// What `give` is told first.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GiveRequest {
    /// The code on the TV as it was typed,
    pub code: String,
    /// or what its QR code held.
    pub link: String,
    /// The app looks for TVs itself, through the system (Bonjour), and says what it finds as `near`.
    pub system_nearby: bool,
}

/// The kind of service a TV that shows a code is found by: libp2p's own, so that TVs and phones of every kind find each
/// other, whichever way they announce themselves.
pub const SERVICE: &str = "_p2p._udp";

/// The start of each address in a TXT record.
const ADDR: &str = "dnsaddr=";

/// What an app announces through the system for a TV.
pub fn announce(tv: &PeerId, addrs: &[Multiaddr]) -> JoinEvent {
    let port = addrs.iter().find_map(|a| {
        a.iter().find_map(|p| match p {
            libp2p::multiaddr::Protocol::Udp(p) | libp2p::multiaddr::Protocol::Tcp(p) => Some(p),
            _ => None,
        })
    });
    let id = tv.to_string();
    JoinEvent::Announce {
        service: SERVICE.into(),
        name: id.chars().rev().take(12).collect(),
        port: port.unwrap_or(9),
        txt: addrs.iter().map(|a| format!("{ADDR}{a}/p2p/{tv}")).filter(|t| t.len() < 256).take(8).collect(),
    }
}

/// A TV as an app found it: the strings of its TXT record.
fn found(txt: &[String]) -> Vec<(PeerId, Multiaddr)> {
    let addrs = txt.iter().take(32).filter_map(|t| t.strip_prefix(ADDR)?.parse::<Multiaddr>().ok());
    addrs
        .filter_map(|mut a| match a.pop()? {
            libp2p::multiaddr::Protocol::P2p(id) => Some((id, a)),
            _ => None,
        })
        .collect()
}

/// What the app says once the person has compared the pictures.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum GiveCommand {
    /// They are the same: hand this over.
    Give {
        #[serde(flatten)]
        gift: Gift,
    },
    /// They aren't, or the person stopped.
    Stop {},
    /// With `systemNearby`, before a TV was found: the strings of the TXT record of one that is there.
    Near { txt: Vec<String> },
}

/// What `give` writes, a line at a time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum GiveEvent {
    /// The TV was found and knows the code: show this, and ask whether the TV shows the same.
    Compare {
        /// One of [`PICTURES`].
        picture: String,
        /// Four digits.
        digits: String,
        /// What the TV calls itself.
        name: String,
        /// What kind of device it is.
        platform: String,
    },
    /// The TV has the invitation: the person presses OK there.
    Handed {},
    /// The TV said yes, and goes on by itself.
    Done {},
    /// Nothing came of it.
    Error {
        /// `code` (can't be one), `notFound`, `wrong`, `busy`, `closed`, `refused` (no on the TV) or `broken`.
        reason: String,
        /// The same in words.
        message: String,
    },
}

/// Options of `give`, for tests.
#[derive(Debug, Clone, Copy, Default)]
pub struct GiveOptions {
    /// Stay on this computer.
    pub local: bool,
}

/// How an exchange with one TV went.
enum Met {
    Tv { stream: Box<Stream>, compare: Compare, name: String, platform: String },
    No(&'static str),
}

async fn meet(handle: Handle, tv: PeerId, addrs: Vec<Multiaddr>, code: String) -> Met {
    let talk = async {
        handle.dial_any(addrs, tv, Duration::from_secs(6)).await.ok()?;
        let mut stream = handle.control.clone().open_stream(tv, StreamProtocol::new(PROTO_TV)).await.ok()?;
        let half = Half::new(true, &code, &handle.peer_id, &tv).ok()?;
        let hello = Hello { v: 1, spake: STANDARD.encode(&half.said), fixed: STANDARD.encode(half.fixed()) };
        write_message(&mut stream, &hello, SMALL).await.ok()?;
        let answer: Answer = read_message(&mut stream, SMALL).await.ok()?;
        match answer.no.as_str() {
            "" => {}
            "busy" => return Some(Met::No("busy")),
            _ => return Some(Met::No("closed")),
        }
        let whole = half.with(&STANDARD.decode(&answer.spake).ok()?, STANDARD.decode(&answer.fixed).ok()?)?;
        let mine = Shown {
            proof: STANDARD.encode(whole.phone_proof),
            random: STANDARD.encode(whole.random),
            ..Shown::default()
        };
        write_message(&mut stream, &mine, SMALL).await.ok()?;
        let shown: Shown = read_message(&mut stream, SMALL).await.ok()?;
        Some(match whole.check(&shown.proof, &shown.random) {
            Some(compare) => Met::Tv { stream: Box::new(stream), compare, name: shown.name, platform: shown.platform },
            None => Met::No("wrong"),
        })
    };
    timeout(TALK, talk).await.ok().flatten().unwrap_or(Met::No("notFound"))
}

/// Finds the TV that shows this code: each one nearby is tried once.
async fn find(handle: &Handle, code: &str, only: Option<(PeerId, Vec<Multiaddr>)>, local: bool) -> Met {
    let mut end = Instant::now() + LOOK;
    let mut asked = HashSet::new();
    let mut talks = FuturesUnordered::new();
    // The most telling answer of those that weren't it.
    let mut worst = "notFound";
    loop {
        let mut near: Vec<(PeerId, Vec<Multiaddr>)> =
            handle.status.read(|s| s.nearby.iter().map(|(p, a)| (*p, a.clone())).collect());
        // The way in the QR code may be an old one: the network is asked too.
        if let Some((tv, addrs)) = &only {
            match near.iter_mut().find(|(id, _)| id == tv) {
                Some((_, known)) => {
                    known.extend(addrs.iter().filter(|a| !known.contains(a)).cloned().collect::<Vec<_>>())
                }
                None => near.push((*tv, addrs.clone())),
            }
        }
        for (tv, addrs) in near {
            let wanted = only.as_ref().is_none_or(|(id, _)| *id == tv);
            let addrs = at_home(addrs, local);
            if wanted && asked.len() < MOST_TVS && !addrs.is_empty() && asked.insert(tv) {
                talks.push(meet(handle.clone(), tv, addrs, code.to_owned()));
            }
        }
        if Instant::now() >= end && talks.is_empty() {
            return Met::No(worst);
        }
        tokio::select! {
            Some(met) = talks.next(), if !talks.is_empty() => match met {
                Met::No("notFound") => {
                    if let Some((tv, _)) = &only {
                        // It may have been a moment's trouble.
                        sleep(Duration::from_millis(500)).await;
                        asked.remove(tv);
                    }
                }
                Met::No(why) => {
                    worst = why;
                    // Another TV may still turn up, but most homes have one.
                    end = end.min(Instant::now() + Duration::from_secs(3));
                    if only.is_some() {
                        return Met::No(why);
                    }
                }
                tv @ Met::Tv { .. } => return tv,
            },
            () = sleep(Duration::from_millis(250)) => {}
        }
    }
}

fn words(reason: &str) -> &'static str {
    match reason {
        "code" => codes::NOT_A_CODE,
        "wrong" => "That isn't the code on the TV. Look again, and type it once more.",
        "busy" => "Somebody else is setting up that TV just now.",
        "closed" => "There were too many wrong codes. Show a new code on the TV.",
        "refused" => "The TV said no.",
        "broken" => "The connection to the TV broke off. Try again.",
        _ => "No TV on this network shows that code.",
    }
}

async fn say<W: AsyncWrite + Unpin>(out: &mut W, event: &GiveEvent) -> io::Result<()> {
    let mut line = serde_json::to_string(event).map_err(io::Error::other)?;
    line.push('\n');
    out.write_all(line.as_bytes()).await?;
    out.flush().await
}

async fn fail<W: AsyncWrite + Unpin>(out: &mut W, reason: &str) -> io::Result<u8> {
    say(out, &GiveEvent::Error { reason: reason.into(), message: words(reason).into() }).await?;
    Ok(1)
}

/// Runs `give`: the first line of the input is a [`GiveRequest`]. Ends with 0 when the TV said yes or the app stopped,
/// 1 when nothing came of it, 2 when the request couldn't be read.
pub async fn give<R, W>(mut input: R, mut output: W, opts: GiveOptions) -> io::Result<u8>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut line = String::new();
    input.read_line(&mut line).await?;
    let request: GiveRequest = serde_json::from_str(&line).unwrap_or_default();
    let (code, only) = match read_link(&request.link) {
        Some((tv, code, addrs)) => (Some(code), Some((tv, addrs))),
        None => (codes::clean(&request.code), None),
    };
    let Some(code) = code else {
        fail(&mut output, "code").await?;
        return Ok(2);
    };
    // A key for this once: the TV needs to know nothing of the phone.
    let layers = Layers { dht: false, relay: false, hole_punch: false, port_map: false, ipv6: false };
    let config = NodeConfig {
        nearby: !opts.local && !request.system_nearby,
        local: opts.local,
        ..NodeConfig::new(Keypair::generate_ed25519(), layers)
    };
    let node = Node::start(config).map_err(io::Error::other)?;
    let handle = node.handle();
    let mut line = Vec::new();
    let met = {
        let mut finding = std::pin::pin!(find(&handle, &code, only, opts.local));
        loop {
            // A line that has only half come is kept.
            tokio::select! {
                met = &mut finding => break met,
                read = input.read_until(b'\n', &mut line) => {
                    read?;
                    // Closing the input gives up, as does anything but a TV the app found.
                    let Ok(GiveCommand::Near { txt }) = serde_json::from_slice(&line) else { return Ok(0) };
                    line.clear();
                    handle.status.nearby_too(found(&txt));
                }
            }
        }
    };
    // What the app went on to find while the TV answered is no answer of the person's.
    let mut line = String::from_utf8(line).unwrap_or_default();
    let (mut stream, compare, name, platform) = match met {
        Met::No(reason) => return fail(&mut output, reason).await,
        Met::Tv { stream, compare, name, platform } => (stream, compare, name, platform),
    };
    let name = name.chars().filter(|c| !c.is_control()).take(60).collect();
    let platform = platform.chars().filter(char::is_ascii_alphanumeric).take(20).collect();
    say(&mut output, &GiveEvent::Compare { picture: compare.picture.into(), digits: compare.digits, name, platform })
        .await?;
    let answer = async {
        loop {
            input.read_line(&mut line).await?;
            match serde_json::from_str(&line) {
                Ok(GiveCommand::Near { .. }) => line.clear(),
                other => return io::Result::Ok(other),
            }
        }
    };
    let Ok(answer) = timeout(PERSON, answer).await else {
        return fail(&mut output, "broken").await;
    };
    let gift = match answer? {
        Ok(GiveCommand::Give { gift }) if gift.is_one() => Some(gift),
        _ => None,
    };
    let handed = Handed { gift };
    if write_message(&mut *stream, &handed, GIFT).await.is_err() {
        return fail(&mut output, "broken").await;
    }
    if handed.gift.is_none() {
        linger(&mut stream).await;
        return Ok(0);
    }
    say(&mut output, &GiveEvent::Handed {}).await?;
    let wait = PERSON + Duration::from_secs(10);
    match timeout(wait, read_message::<_, Taken>(&mut *stream, SMALL)).await {
        Ok(Ok(Taken { ok: true })) => {
            say(&mut output, &GiveEvent::Done {}).await?;
            Ok(0)
        }
        Ok(Ok(_)) => fail(&mut output, "refused").await,
        _ => fail(&mut output, "broken").await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meet(phone_code: &str, tv_code: &str, swap: bool) -> (Option<Compare>, Option<Compare>) {
        let (p, t) = (PeerId::random(), PeerId::random());
        let phone = Half::new(true, phone_code, &p, &t).expect("fine");
        // Somebody in between has another ID than the one the TV sees.
        let tv = Half::new(false, tv_code, &if swap { PeerId::random() } else { p }, &t).expect("fine");
        let (said_p, fixed_p) = (phone.said.clone(), phone.fixed().to_vec());
        let (said_t, fixed_t) = (tv.said.clone(), tv.fixed().to_vec());
        let (phone, tv) = (phone.with(&said_t, fixed_t).expect("fine"), tv.with(&said_p, fixed_p).expect("fine"));
        let text = |b: &[u8]| STANDARD.encode(b);
        // One end's own proof sent back is none.
        assert!(phone.check(&text(&phone.phone_proof), &text(&tv.random)).is_none());
        // Nor may a random number change after it was fixed.
        assert!(tv.check(&text(&phone.phone_proof), &text(&[7; 32])).is_none());
        (phone.check(&text(&tv.tv_proof), &text(&tv.random)), tv.check(&text(&phone.phone_proof), &text(&phone.random)))
    }

    #[test]
    fn both_show_the_same_only_with_the_same_code_and_ends() {
        let (phone, tv) = meet("K7QM2XHD", "K7QM2XHD", false);
        assert!(phone.is_some());
        assert_eq!(phone, tv);
        assert_eq!(meet("K7QM2XHD", "K7QM2XHE", false), (None, None));
        assert_eq!(meet("K7QM2XHD", "K7QM2XHD", true), (None, None));
        assert_eq!(PICTURES.iter().collect::<HashSet<_>>().len(), 64);
    }

    #[test]
    fn a_password_goes_only_with_a_file_and_is_never_shown() {
        let gift = |file: &str, password: &str, address: &str| Gift {
            file: file.into(),
            password: password.into(),
            address: address.into(),
            code: "A".into(),
            ..Gift::default()
        };
        assert!(gift("QUJD", "", "").is_one() && gift("QUJD", "a secret", "").is_one());
        assert!(gift("", "", "http://192.168.1.2").is_one() && !gift("", "a secret", "http://192.168.1.2").is_one());
        assert!(!format!("{:?}", gift("QUJD", "a secret", "")).contains("secret"));
    }

    #[test]
    fn what_a_tv_announces_is_found_by_a_phone() {
        let tv = PeerId::random();
        let at: Multiaddr = "/ip4/192.168.1.20/udp/4001/quic-v1".parse().expect("fine");
        let JoinEvent::Announce { service, port, txt, .. } = announce(&tv, std::slice::from_ref(&at)) else {
            panic!("an announcement")
        };
        assert_eq!((service.as_str(), port), (SERVICE, 4001));
        assert_eq!(found(&txt), [(tv, at)]);
        assert!(found(&["x".into(), "dnsaddr=/ip4/192.168.1.20/tcp/1".into()]).is_empty());
    }

    #[test]
    fn a_tvs_qr_code_is_read_back_and_leads_nowhere_else() {
        let tv = PeerId::random();
        let addrs: Vec<Multiaddr> = ["/ip4/192.168.1.20/tcp/4001", "/ip4/8.8.8.8/tcp/53", "/ip4/127.0.0.1/tcp/9797"]
            .map(|a| a.parse().expect("fine"))
            .into();
        let (id, code, read) = read_link(&link(&tv, "K7QM-2XHD", &addrs)).expect("fine");
        assert_eq!((id, code.as_str(), &read), (tv, "K7QM2XHD", &addrs));
        assert_eq!(at_home(read, false), addrs[..1]);
        for bad in
            ["", "wittymedia://p2p/x?s=1", "wittymedia://tv/x?code=K7QM2XHD", &format!("wittymedia://tv/{tv}?code=1")]
        {
            assert!(read_link(bad).is_none(), "{bad}");
        }
    }
}
