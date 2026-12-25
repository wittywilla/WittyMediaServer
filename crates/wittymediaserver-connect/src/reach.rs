// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Whether other computers can reach this one. A relay, or a computer of the public network, is asked to call it at each
//! of its addresses (AutoNAT v2, the asking side).
//!
//! libp2p's own asks about an address once and never again. But ports are opened by hand while somebody looks at the page,
//! routers forget, and a port is closed again. So this one goes on asking: soon after a "no", seldom after a "yes".

use std::{
    collections::{HashMap, HashSet},
    io,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use futures::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, StreamExt as _, future::join_all};
use libp2p::{Multiaddr, PeerId, StreamProtocol, multiaddr::Protocol};

use crate::node::{Handle, StatusInner, ip_of, relay_of, spoken};

/// Asks to be called.
pub const ASK: &str = "/libp2p/autonat/2/dial-request";
/// Is called.
pub const CALL: &str = "/libp2p/autonat/2/dial-back";

/// How often it looks whether an address is due.
const LOOK: Duration = Duration::from_secs(15);
/// After a "no", then twice that and so on, up to the last.
const AFTER_NO: Duration = Duration::from_secs(60);
const AFTER_NO_MOST: Duration = Duration::from_secs(300);
const AFTER_YES: Duration = Duration::from_secs(1800);
/// The one asked may try for long before it says no.
const ANSWER: Duration = Duration::from_secs(60);
const MOST: usize = 8192;
/// The most it sends to prove that it means it, when the address isn't the one it is connected from.
const MOST_PROOF: u64 = 100_000;

#[derive(Clone, PartialEq, prost::Message)]
struct Message {
    #[prost(oneof = "Kind", tags = "1, 2, 3, 4")]
    kind: Option<Kind>,
}

#[derive(Clone, PartialEq, prost::Oneof)]
enum Kind {
    #[prost(message, tag = "1")]
    Ask(Request),
    #[prost(message, tag = "2")]
    Answer(Response),
    #[prost(message, tag = "3")]
    WantsProof(WantsProof),
    #[prost(message, tag = "4")]
    Proof(Proof),
}

#[derive(Clone, PartialEq, prost::Message)]
struct Request {
    #[prost(bytes = "vec", repeated, tag = "1")]
    addrs: Vec<Vec<u8>>,
    #[prost(fixed64, tag = "2")]
    nonce: u64,
}

#[derive(Clone, PartialEq, prost::Message)]
struct Response {
    #[prost(int32, tag = "1")]
    status: i32,
    #[prost(uint32, tag = "2")]
    index: u32,
    #[prost(int32, tag = "3")]
    dial: i32,
}

#[derive(Clone, PartialEq, prost::Message)]
struct WantsProof {
    #[prost(uint32, tag = "1")]
    index: u32,
    #[prost(uint64, tag = "2")]
    bytes: u64,
}

#[derive(Clone, PartialEq, prost::Message)]
struct Proof {
    #[prost(bytes = "vec", tag = "1")]
    data: Vec<u8>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct Called {
    #[prost(fixed64, tag = "1")]
    nonce: u64,
}

const OK: i32 = 200;
/// It called and nobody answered.
const NO_ANSWER: i32 = 100;

fn bad(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

async fn write<S: AsyncWrite + Unpin>(stream: &mut S, message: &impl prost::Message) -> io::Result<()> {
    stream.write_all(&message.encode_length_delimited_to_vec()).await?;
    stream.flush().await
}

async fn read<S: AsyncRead + Unpin, M: prost::Message + Default>(stream: &mut S) -> io::Result<M> {
    let mut length = 0_usize;
    for shift in [0, 7, 14] {
        let mut byte = [0];
        stream.read_exact(&mut byte).await?;
        length |= usize::from(byte[0] & 0x7f) << shift;
        if byte[0] & 0x80 == 0 {
            if length > MOST {
                break;
            }
            let mut body = vec![0; length];
            stream.read_exact(&mut body).await?;
            return M::decode(&body[..]).map_err(|_| bad("not a message"));
        }
    }
    Err(bad("too long a message"))
}

/// The numbers of the calls asked for, and whether each came.
type Calls = Arc<Mutex<HashMap<u64, bool>>>;

fn lock(calls: &Calls) -> std::sync::MutexGuard<'_, HashMap<u64, bool>> {
    calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Asks one peer to call one address. `None` when it said neither yes nor no.
async fn ask<S>(mut stream: S, address: &Multiaddr, calls: &Calls) -> io::Result<Option<bool>>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut number = [0; 8];
    getrandom::fill(&mut number).map_err(|e| io::Error::other(e.to_string()))?;
    let nonce = u64::from_le_bytes(number);
    lock(calls).insert(nonce, false);
    let said = async {
        let request = Request { addrs: vec![address.to_vec()], nonce };
        write(&mut stream, &Message { kind: Some(Kind::Ask(request)) }).await?;
        loop {
            match read::<_, Message>(&mut stream).await?.kind {
                Some(Kind::Answer(a)) if a.status == OK => return Ok(Some(a.dial)),
                Some(Kind::Answer(_)) => return Ok(None),
                Some(Kind::WantsProof(w)) if w.index == 0 && w.bytes <= MOST_PROOF => {
                    let mut left = w.bytes as usize;
                    while left > 0 {
                        let data = vec![0; left.min(4096)];
                        left -= data.len();
                        write(&mut stream, &Message { kind: Some(Kind::Proof(Proof { data })) }).await?;
                    }
                }
                _ => return Err(bad("not an answer")),
            }
        }
    };
    let said = tokio::time::timeout(ANSWER, said).await;
    // It counts only when the call really came.
    let came = lock(calls).remove(&nonce).unwrap_or(false);
    Ok(match said.map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?? {
        Some(OK) if came => Some(true),
        Some(NO_ANSWER) => Some(false),
        _ => None,
    })
}

async fn called<S: AsyncRead + AsyncWrite + Unpin>(mut stream: S, calls: Calls) -> io::Result<()> {
    let call: Called = read(&mut stream).await?;
    match lock(&calls).get_mut(&call.nonce) {
        Some(came) => *came = true,
        None => return Err(bad("nobody asked for this call")),
    }
    // "OK" is 0, which is said with an empty message.
    stream.write_all(&[0]).await?;
    stream.close().await
}

/// What is known about one address.
#[derive(Debug, Clone, Copy)]
struct Known {
    due: Instant,
    /// How many times in a row it was "no".
    noes: u32,
    yes: bool,
}

impl Known {
    fn new(now: Instant) -> Self {
        Known { due: now, noes: 0, yes: false }
    }

    /// Takes an answer in. Says what is to be shown now, if that is known.
    fn hear(&mut self, answer: Option<bool>, now: Instant) -> Option<bool> {
        match answer {
            Some(true) => *self = Known { due: now + AFTER_YES, noes: 0, yes: true },
            Some(false) => {
                self.noes += 1;
                self.due = now + (AFTER_NO * 2_u32.pow(self.noes.min(4) - 1)).min(AFTER_NO_MOST);
                // One lost call is no proof that a port which was open is closed.
                if self.yes && self.noes < 2 {
                    return Some(true);
                }
                self.yes = false;
            }
            None => {
                self.due = now + AFTER_NO;
                return None;
            }
        }
        Some(self.yes)
    }
}

/// The addresses to ask about: what may be this computer's own on the internet.
fn addresses(s: &StatusInner) -> Vec<Multiaddr> {
    let mut out: Vec<Multiaddr> = Vec::new();
    for a in s.external.iter().filter(|a| relay_of(a).is_none() && spoken(a)) {
        let plain: Multiaddr = a.iter().filter(|p| !matches!(p, Protocol::P2p(_))).collect();
        if !out.contains(&plain) {
            out.push(plain);
        }
    }
    out
}

/// Who is asked about an address: best somebody who sees this computer at that very address. A WittyRelay calls no
/// other, so its "no" would say nothing.
fn whom(s: &StatusInner, address: &Multiaddr) -> Option<PeerId> {
    let at = ip_of(address);
    let here = |p: &PeerId| s.conns.values().any(|(who, _)| who == p);
    let sees = |p: &PeerId| s.seen_from.iter().any(|(who, ip)| who == p && Some(*ip) == at);
    let mut all = s.callers.iter().filter(|p| here(p));
    all.clone().find(|p| sees(p)).or_else(|| all.find(|p| !s.registrars.contains(p))).copied()
}

fn show(s: &mut StatusInner, address: &Multiaddr, yes: bool) {
    s.reachable.retain(|a| a != address);
    s.unreachable.retain(|a| a != address);
    if yes { s.reachable.push(address.clone()) } else { s.unreachable.push(address.clone()) }
}

/// Asks about all of these at once. The questions go out before the first call comes: a call is a connection too, one on
/// which its maker takes no questions. Afterwards the calls are hung up.
async fn round(handle: Handle, due: Vec<(PeerId, Multiaddr)>, calls: Calls) -> Vec<(Multiaddr, Option<bool>)> {
    let to = |s: &StatusInner| -> HashSet<_> {
        s.conns.iter().filter(|(_, (who, _))| due.iter().any(|(p, _)| p == who)).map(|(id, _)| *id).collect()
    };
    let before = handle.status.read(to);
    let mut streams = Vec::new();
    for (peer, address) in &due {
        let stream = handle.control.clone().open_stream(*peer, StreamProtocol::new(ASK)).await;
        streams.push((address.clone(), stream));
    }
    let answers = join_all(streams.into_iter().map(async |(address, stream)| {
        let answer = match stream {
            Ok(stream) => ask(stream, &address, &calls).await.ok().flatten(),
            Err(_) => None,
        };
        (address, answer)
    }))
    .await;
    handle.hang_up(handle.status.read(to).difference(&before).copied().collect());
    answers
}

/// Goes on asking for as long as the node runs.
pub async fn keep(handle: Handle, mut coming: libp2p_stream::IncomingStreams) {
    let calls = Calls::default();
    let mut known: HashMap<Multiaddr, Known> = HashMap::new();
    let mut look = tokio::time::interval(LOOK);
    look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut asking = futures::stream::FuturesUnordered::new();
    loop {
        tokio::select! {
            Some((_, stream)) = coming.next() => {
                tokio::spawn(tokio::time::timeout(ANSWER, called(stream, calls.clone())));
            }
            Some(answers) = asking.next() => {
                for (address, answer) in answers {
                    let Some(one) = known.get_mut(&address) else { continue };
                    if let Some(yes) = one.hear(answer, Instant::now()) {
                        handle.status.write(|s| show(s, &address, yes));
                    }
                }
            }
            _ = look.tick(), if asking.is_empty() => {
                let now = Instant::now();
                let (own, stale) = handle.status.read(|s| {
                    let own = addresses(s);
                    let stale = s.reachable.iter().chain(&s.unreachable).any(|a| !own.contains(a));
                    (own, stale)
                });
                known.retain(|a, _| own.contains(a));
                if stale {
                    handle.status.write(|s| {
                        s.reachable.retain(|a| own.contains(a));
                        s.unreachable.retain(|a| own.contains(a));
                    });
                }
                let due: Vec<_> = own
                    .into_iter()
                    .filter(|a| known.entry(a.clone()).or_insert_with(|| Known::new(now)).due <= now)
                    .filter_map(|a| Some((handle.status.read(|s| whom(s, &a))?, a)))
                    .collect();
                if !due.is_empty() {
                    asking.push(round(handle.clone(), due, calls.clone()));
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::node::{Node, NodeConfig};

    #[test]
    fn a_no_is_asked_again_soon_and_one_no_takes_no_yes_back() {
        let now = Instant::now();
        let mut one = Known::new(now);
        let mut waits = Vec::new();
        for _ in 0..5 {
            assert_eq!(one.hear(Some(false), now), Some(false));
            waits.push((one.due - now).as_secs());
        }
        assert_eq!(waits, [60, 120, 240, 300, 300]);
        assert_eq!(one.hear(Some(true), now), Some(true), "the port was opened");
        assert_eq!((one.due - now).as_secs(), 1800);
        assert_eq!(one.hear(None, now), None, "nobody could say");
        assert_eq!(one.hear(Some(false), now), Some(true), "once");
        assert_eq!((one.due - now).as_secs(), 60);
        assert_eq!(one.hear(Some(false), now), Some(false), "twice: it is closed");
    }

    #[test]
    fn only_who_sees_the_address_is_asked_or_somebody_who_isnt_a_wittyrelay() {
        let (relay, other) = (PeerId::random(), PeerId::random());
        let at: Multiaddr = "/ip4/203.0.113.7/udp/4001/quic-v1".parse().unwrap();
        let mut s = StatusInner { callers: [relay, other].into(), ..StatusInner::default() };
        s.registrars.insert(relay);
        assert_eq!(whom(&s, &at), None, "nobody is connected");
        s.conns.insert(libp2p::swarm::ConnectionId::new_unchecked(1), (relay, at.clone()));
        assert_eq!(whom(&s, &at), None, "a WittyRelay that sees another address");
        s.conns.insert(libp2p::swarm::ConnectionId::new_unchecked(2), (other, at.clone()));
        assert_eq!(whom(&s, &at), Some(other));
        s.seen_from.push((relay, "203.0.113.7".parse().unwrap()));
        assert_eq!(whom(&s, &at), Some(relay));
    }
    /// Two nodes on this computer: one asks the other, which is what a WittyRelay runs too, to call it.
    #[tokio::test]
    async fn an_open_port_is_yes_and_a_closed_one_no() {
        let start = |server| {
            let key = libp2p::identity::Keypair::generate_ed25519();
            let layers = wms_p2p::Layers { dht: false, relay: false, hole_punch: false, port_map: false, ipv6: false };
            Node::start(NodeConfig {
                listen: vec!["/ip4/127.0.0.1/udp/0/quic-v1".parse().unwrap()],
                local: true,
                server,
                ..NodeConfig::new(key, layers)
            })
            .unwrap()
        };
        let (me, relay) = (start(true), start(true));
        let (a, b) = (me.handle(), relay.handle());
        let place = async |h: &Handle| {
            for _ in 0..200 {
                if let Some(at) = h.status.read(|s| s.listen.first().cloned()) {
                    return at;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            panic!("it never listened");
        };
        let (mine, theirs) = (place(&a).await, place(&b).await);
        let who = b.status.read(|s| s.me).unwrap();
        a.dial(theirs, who, Duration::from_secs(10)).await.unwrap();
        let mut coming = a.control.clone().accept(StreamProtocol::new(CALL)).unwrap();
        let calls = Calls::default();
        let heard = calls.clone();
        tokio::spawn(async move {
            while let Some((_, stream)) = coming.next().await {
                let _ = called(stream, heard.clone()).await;
            }
        });
        let free = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let closed: Multiaddr = format!("/ip4/127.0.0.1/udp/{free}/quic-v1").parse().unwrap();
        for _ in 0..2 {
            let due = vec![(who, mine.clone()), (who, closed.clone())];
            let answers = round(a.clone(), due, calls.clone()).await;
            assert_eq!(answers, [(mine.clone(), Some(true)), (closed.clone(), Some(false))]);
            // Its calls are hung up, or the next question might go out on one of them.
            for _ in 0..200 {
                if a.status.read(|s| s.conns.len()) == 1 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert_eq!(a.status.read(|s| s.conns.len()), 1);
        }
        assert!(lock(&calls).is_empty());
    }
}
