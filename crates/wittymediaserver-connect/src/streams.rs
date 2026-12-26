// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server does with a stream a device opens: carries its HTTP to the server's listener, or takes its invite or
//! its code.

use std::{net::SocketAddr, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use futures::io::AsyncWriteExt;
use libp2p::PeerId;
use libp2p_stream::Stream;
use subtle::ConstantTimeEq;
use tokio::{
    io::AsyncWriteExt as _,
    net::TcpStream,
    time::{Instant, timeout},
};
use tokio_util::compat::FuturesAsyncReadCompatExt;
use wms_p2p::control::{Attempt, EnrolAnswer, EnrolEvent};

use crate::{
    forward,
    frame::{SMALL, read_message, write_message},
    server::web_addrs,
    shared::{Ctx, StreamGuard},
    wire::{EnrolRequest, EnrolResponse, JoinAnswer, JoinChallenge, JoinHello, Meet, NONCE_LEN, Where, join_proof},
};

const BAD_REQUEST: &[u8] = b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\nContent-Length: 0\r\n\r\n";
/// How long a device that isn't listed gets to say what it wants, before it hears that it isn't.
const REFUSED_WAIT: Duration = Duration::from_secs(5);

/// Serves one device's HTTP stream, or a web page's (`web`). `relayed`: it came through a relay.
pub async fn serve_http<S>(ctx: Ctx, peer: PeerId, stream: S, web: bool, relayed: bool)
where
    S: futures::AsyncRead + futures::AsyncWrite + Unpin,
{
    let shared = &ctx.shared;
    let listed = shared.listed(&peer);
    if !shared.may_connect(&peer) {
        shared.count(|c| c.refused_not_listed += 1);
        shared.attempt(Attempt {
            device: peer.to_string(),
            kind: "connect".into(),
            step: "sign-in".into(),
            code: "not-listed".into(),
            reason: "This device isn't on the server's list.".into(),
            ..Attempt::default()
        });
        // The app can say so, rather than that the server can't be reached.
        if let Some(_place) = StreamGuard::take(shared, peer) {
            let mut device = stream.compat();
            let _ = timeout(REFUSED_WAIT, async {
                let _ = forward::read_head(&mut device).await;
                let answer = forward::refusal(
                    "403 Forbidden",
                    "device_not_listed",
                    "This device was taken off the server's list",
                    "Ask whoever runs the server for a new invitation.",
                );
                let _ = device.write_all(&answer).await;
                let _ = device.shutdown().await;
            })
            .await;
        }
        return;
    }
    let Some(_place) = StreamGuard::take(shared, peer) else {
        shared.count(|c| c.refused_too_many += 1);
        return;
    };
    // A device may use a relay beside a straight connection.
    let path = if relayed { "relayed" } else { ctx.handle.status.path_of(&peer).map_or("direct", |(path, _)| path) };
    shared.note_path(&peer, path, listed);
    if path == "relayed" {
        shared.count(|c| c.streams_relayed += 1);
    } else {
        shared.count(|c| c.streams_direct += 1);
    }
    let mut device = stream.compat();
    let (head, rest) = match timeout(forward::HEAD_WAIT, forward::read_head(&mut device)).await {
        Ok(Ok(got)) => got,
        Ok(Err(Ok(_))) => {
            let _ = device.write_all(BAD_REQUEST).await;
            return;
        }
        _ => return,
    };
    let Ok(head) = forward::rewrite_head(&head, &shared.secret, &peer.to_string(), path, web) else {
        let _ = device.write_all(BAD_REQUEST).await;
        return;
    };
    let port = shared.live(|l| l.http_port);
    let Ok(mut server) = TcpStream::connect(("127.0.0.1", port)).await else {
        let answer = forward::refusal(
            "502 Bad Gateway",
            "server_starting",
            "The server is starting or stopping",
            "Try again in a moment.",
        );
        let _ = device.write_all(&answer).await;
        return;
    };
    if path == "relayed" {
        let kbps = || shared.live(|l| l.relay_kbps);
        let piped = forward::pipe_paced(&mut device, &mut server, &head, &rest, &shared.relay_pace, kbps).await;
        if let Ok((_, down)) = piped {
            shared.count(|c| c.relayed_bytes_sent += down);
        }
    } else {
        let _ = forward::pipe(&mut device, &mut server, &head, &rest).await;
    }
}

/// The most an answer waits for the owner's relays to hear of a new device: an answer the device stops waiting for is
/// worth less than one a moment late.
const RELAY_WAIT: Duration = Duration::from_secs(7);

async fn answer_enrol(stream: &mut Stream, ctx: &Ctx, got: Option<EnrolAnswer>, deadline: Instant) {
    let response = match got {
        Some(a) if a.ok => {
            let addrs = if a.addrs.is_empty() { best_addrs(ctx) } else { a.addrs };
            // The server sent the list with the device on it before its answer: the relays hear of it before the
            // device does, so its next connection, with its own key, gets through them at once.
            let left = deadline.saturating_duration_since(Instant::now()).min(RELAY_WAIT);
            let relay_ready = ctx.shared.register_now(left).await;
            EnrolResponse {
                ok: true,
                code: a.code,
                server_name: a.server_name,
                addrs,
                relay_ready,
                ..EnrolResponse::default()
            }
        }
        Some(a) => {
            EnrolResponse { number: a.number, server_name: a.server_name, ..EnrolResponse::no(&a.reason, &a.error) }
        }
        None => EnrolResponse::no("refused", "The server couldn't answer just now. Try again."),
    };
    let _ = write_message(stream, &response, SMALL).await;
}

/// Where this server can be found, the best first.
fn best_addrs(ctx: &Ctx) -> Vec<String> {
    let mut addrs = ctx.handle.status.addrs();
    let whole = ctx.shared.live(|l| l.whole.clone());
    crate::introducers::best_first(&mut addrs, |relay| whole.contains(relay));
    addrs.iter().map(ToString::to_string).collect()
}

/// Tells a listed device where this server can be found now.
pub async fn serve_where(ctx: Ctx, peer: PeerId, mut stream: Stream) {
    if !ctx.shared.listed(&peer) {
        return;
    }
    // This computer's own address leads nobody here from another one, and took the place of a relay's.
    let local = ctx.shared.live(|l| l.local);
    let useful = |a: &str| local || !["/ip4/127.", "/ip6/::1/"].iter().any(|own| a.starts_with(own));
    let mut addrs = best_addrs(&ctx);
    addrs.retain(|a| useful(a));
    addrs.truncate(10);
    // A browser finds its own at the end, both straight ones and relays'; an app leaves those alone. All of it has to
    // fit a small message.
    let (relays, straight): (Vec<_>, Vec<_>) =
        web_addrs(&ctx.shared, &ctx.handle).into_iter().partition(|a| crate::node::relay_of(a).is_some());
    let straight = straight.iter().map(ToString::to_string).filter(|a| useful(a)).take(4);
    addrs.extend(straight.chain(relays.iter().take(4).map(ToString::to_string)));
    let _ = timeout(Duration::from_secs(10), write_message(&mut stream, &Where { v: 1, addrs }, SMALL)).await;
    let _ = stream.close().await;
}

/// How long, and how often, the router is opened for a browser.
const KNOCKS: u32 = 30;
const KNOCK_EVERY: Duration = Duration::from_millis(200);

/// When the router was opened last, and for whom: four times a minute for each browser, as a page that is loaded again
/// asks anew, and twenty times in all.
#[derive(Debug, Default)]
pub struct Meetings(Vec<(PeerId, Instant)>);

impl Meetings {
    fn may(&mut self, peer: PeerId) -> bool {
        self.0.retain(|(_, at)| at.elapsed() < Duration::from_secs(60));
        if self.0.iter().filter(|(p, _)| *p == peer).count() >= 4 || self.0.len() >= 20 {
            return false;
        }
        self.0.push((peer, Instant::now()));
        true
    }
}

/// Lets a listed browser in at this computer's own router, and tells it where that is.
pub async fn serve_meet(ctx: Ctx, peer: PeerId, mut stream: Stream) {
    if !ctx.shared.listed(&peer) {
        return;
    }
    // One place among the device's streams, for as long as it knocks.
    let Some(_place) = StreamGuard::take(&ctx.shared, peer) else { return };
    let talk = async {
        let asked = read_message::<_, Meet>(&mut stream, SMALL).await?;
        let mut addrs = web_addrs(&ctx.shared, &ctx.handle);
        addrs.retain(|a| crate::node::relay_of(a).is_none());
        addrs.truncate(8);
        let addrs = addrs.iter().map(ToString::to_string).collect();
        write_message(&mut stream, &Where { v: 1, addrs }, SMALL).await?;
        std::io::Result::Ok(asked)
    };
    let Ok(Ok(asked)) = timeout(Duration::from_secs(10), talk).await else { return };
    let _ = stream.close().await;
    let local = ctx.shared.live(|l| l.local);
    let mut seen: Vec<SocketAddr> = asked.seen.iter().filter_map(|a| a.parse().ok()).collect();
    // Only at ports a browser may have got, never at a service.
    seen.retain(|a| a.port() >= 1024 && (local || crate::node::public_ip(a.ip())));
    seen.truncate(2);
    if seen.is_empty() || !ctx.shared.live(|l| l.meetings.may(peer)) {
        return;
    }
    let relayed = || ctx.handle.status.path_of(&peer).is_some_and(|(path, _)| path == "relayed");
    // A page that was closed or loaded again may still seem to be here straight: that says nothing of the new one.
    let before = relayed();
    for _ in 0..KNOCKS {
        for at in &seen {
            ctx.handle.opener.knock(*at).await;
        }
        tokio::time::sleep(KNOCK_EVERY).await;
        if before && !relayed() {
            break;
        }
    }
}

/// Takes a device's invite.
pub async fn serve_enrol(ctx: Ctx, peer: PeerId, mut stream: Stream) {
    let wait = Duration::from_secs(ctx.shared.live(|l| l.limits.enrol_secs));
    let deadline = Instant::now() + wait.saturating_sub(Duration::from_secs(1));
    let _ = timeout(wait, enrol_talk(&ctx, peer, &mut stream, deadline)).await;
    let _ = stream.close().await;
}

async fn enrol_talk(ctx: &Ctx, peer: PeerId, stream: &mut Stream, deadline: Instant) {
    let (shared, id) = (&ctx.shared, peer.to_string());
    let from = ctx.handle.status.address_of(&peer);
    let windows = shared.live(|l| l.windows.clone());
    let too_many = EnrolResponse::no("too-many-tries", "Too many tries. Wait a minute and try again.");
    if !windows.allow_from(&from) {
        shared.count(|c| c.enrols_refused += 1);
        let _ = write_message(stream, &too_many, SMALL).await;
        return;
    }
    shared.count(|c| c.enrols += 1);
    let request = match read_message::<_, EnrolRequest>(stream, SMALL).await {
        Ok(r) if r.v == 1 => r,
        _ => {
            let _ = write_message(
                stream,
                &EnrolResponse::no("wrong", "That isn't an invite this server understands."),
                SMALL,
            )
            .await;
            return;
        }
    };
    // Everyone with the same file shows it from the same key, so there it is the device they speak for that is counted:
    // one that keeps trying doesn't hold up the others.
    if !windows.allow_key(if request.device.is_empty() { &id } else { &request.device }) {
        shared.count(|c| c.enrols_refused += 1);
        let _ = write_message(stream, &too_many, SMALL).await;
        return;
    }
    let relayed = through_relay(ctx, &peer);
    let event = EnrolEvent {
        kind: "invite".into(),
        id,
        secret: request.secret,
        name: request.name,
        platform: request.platform,
        device: request.device,
        device_sig: request.device_sig,
        from,
        relayed,
        ..EnrolEvent::default()
    };
    // The server holds a device that waits for a yes on the line for a while.
    let got = shared.ask_server(event, Duration::from_secs(18)).await;
    answer_enrol(stream, ctx, got, deadline).await;
}

/// Whether a peer reaches this server through a relay.
fn through_relay(ctx: &Ctx, peer: &PeerId) -> bool {
    ctx.handle.status.path_of(peer).is_some_and(|(way, _)| way == "relayed")
}

/// Takes a device's code.
pub async fn serve_join(ctx: Ctx, peer: PeerId, mut stream: Stream) {
    let wait = Duration::from_secs(ctx.shared.live(|l| l.limits.join_secs));
    let deadline = Instant::now() + wait.saturating_sub(Duration::from_secs(1));
    let _ = timeout(wait, join_talk(&ctx, peer, &mut stream, deadline)).await;
    let _ = stream.close().await;
}

fn refuse(reason: &str, words: &str) -> JoinChallenge {
    JoinChallenge { reason: reason.into(), error: words.into(), ..JoinChallenge::default() }
}

async fn join_talk(ctx: &Ctx, peer: PeerId, stream: &mut Stream, deadline: Instant) {
    let (shared, id) = (&ctx.shared, peer.to_string());
    let from = ctx.handle.status.address_of(&peer);
    // The same counts as invites: a stranger gets no more tries by asking another way.
    let windows = shared.live(|l| l.windows.clone());
    if !windows.allow(&id, &from) {
        let _ = write_message(stream, &refuse("too-many-tries", "Too many tries. Wait a minute and try again."), SMALL)
            .await;
        return;
    }
    let not_a_code = refuse("wrong", "That isn't a code this server understands.");
    let hello = match read_message::<_, JoinHello>(stream, SMALL).await {
        Ok(h) if h.v == 1 => h,
        _ => {
            let _ = write_message(stream, &not_a_code, SMALL).await;
            return;
        }
    };
    let device_nonce = STANDARD.decode(&hello.nonce).unwrap_or_default();
    if device_nonce.len() != NONCE_LEN {
        let _ = write_message(stream, &not_a_code, SMALL).await;
        return;
    }
    let at = crate::shared::now();
    let proof_key = shared.live(|l| {
        l.joins.iter().find(|j| j.find == hello.find && j.expires_at > at).and_then(|j| wms_p2p::codes::unhex(&j.proof))
    });
    let Some(proof_key) = proof_key else {
        let _ = write_message(stream, &refuse("wrong", "No such code is waiting on this server."), SMALL).await;
        return;
    };
    let mut server_nonce = [0_u8; NONCE_LEN];
    if getrandom::fill(&mut server_nonce).is_err() {
        let _ = write_message(stream, &refuse("refused", "The server couldn't answer."), SMALL).await;
        return;
    }
    let me = ctx.handle.peer_id;
    let challenge = JoinChallenge {
        ok: true,
        nonce: STANDARD.encode(server_nonce),
        proof: STANDARD.encode(join_proof(&proof_key, "server", &device_nonce, &server_nonce, &me, &peer)),
        ..JoinChallenge::default()
    };
    if write_message(stream, &challenge, SMALL).await.is_err() {
        return;
    }
    let Ok(answer) = read_message::<_, JoinAnswer>(stream, SMALL).await else { return };
    let got = STANDARD.decode(&answer.proof).unwrap_or_default();
    let want = join_proof(&proof_key, "device", &device_nonce, &server_nonce, &me, &peer);
    let proved = !want.is_empty() && bool::from(got.as_slice().ct_eq(want.as_slice()));
    let relayed = through_relay(ctx, &peer);
    let event = EnrolEvent {
        kind: "code".into(),
        id,
        find: hello.find,
        proved,
        name: hello.name,
        platform: hello.platform,
        device: hello.device,
        device_sig: hello.device_sig,
        from,
        relayed,
        ..EnrolEvent::default()
    };
    let got = shared.ask_server(event, Duration::from_secs(10)).await;
    answer_enrol(stream, ctx, got, deadline).await;
}
