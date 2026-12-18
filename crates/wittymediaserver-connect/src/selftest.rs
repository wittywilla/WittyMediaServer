// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The two questions the owner can ask: does a device away from home get through (the connection test), and what does
//! this relay allow (the relay check). Each is asked from a node of its own, made for the purpose and gone after.

use std::time::Duration;

use libp2p::{Multiaddr, PeerId, StreamProtocol, identity::Keypair};
use tokio::time::{sleep, timeout};
use wms_p2p::{
    Layers,
    control::{RelayChecked, TestStep, Tested},
};

use crate::{
    client::{connect, probe},
    frame::{SMALL, read_message},
    node::{Node, NodeConfig},
    registrar::parse_relay_addr,
    shared::Ctx,
    wire::{Offer, PROTO_HTTP, PROTO_RELAY_INFO},
};

fn step(name: &str, state: &str, detail: String) -> TestStep {
    TestStep { name: name.into(), state: state.into(), detail }
}

/// Connects to this server the way an app away from home would, from a second node made for the test: finds it by its
/// ID, connects through whatever path there is, and sends a request. The test node sits on this same computer, so a
/// direct connection it makes says little; what counts is that the server was found and answered.
pub async fn connection_test(ctx: Option<Ctx>, reference: u64) -> Tested {
    let mut steps = Vec::new();
    let Some(ctx) = ctx else {
        steps.push(step("Test", "fail", "The helper isn't running yet: turn peer to peer on and try again.".into()));
        return Tested { reference, steps };
    };
    let (layers, local, server_id) = ctx.shared.live(|l| (l.layers, l.local, l.server_id.clone()));
    let Ok(server) = server_id.parse::<PeerId>() else {
        steps.push(step("Test", "fail", "The server's ID isn't known to the helper yet.".into()));
        return Tested { reference, steps };
    };
    let hints: Vec<Multiaddr> = ctx.handle.status.addrs();
    let keypair = Keypair::generate_ed25519();
    let layers = Layers { port_map: false, ipv6: false, dht: false, ..layers };
    let node = match Node::start(NodeConfig { keypair, listen: Vec::new(), layers, static_relays: Vec::new(), local }) {
        Ok(node) => node,
        Err(e) => {
            steps.push(step("Test", "fail", format!("The test couldn't start: {e}")));
            return Tested { reference, steps };
        }
    };
    let handle = node.handle();
    // The test's key is let in for two minutes and then forgotten.
    ctx.shared.allow_briefly(handle.peer_id, Duration::from_secs(120));
    if let Err(why) = connect(&handle, server, &hints, Duration::from_secs(75)).await {
        steps.push(step(
            "Finding this server",
            "fail",
            format!("A second node on this computer looked for this server by its ID and couldn't connect: {why}. If you only just turned this on, wait two minutes and try again."),
        ));
        return Tested { reference, steps };
    }
    steps.push(step("Finding this server", "ok", "A second node on this computer found this server by its ID.".into()));
    match handle.status.path_of(&server) {
        Some(("relayed", _)) => steps.push(step(
            "Connecting",
            "ok",
            "It connected through a relay, encrypted to this server's key. This is how an app away from home starts, before it tries for a direct connection.".into(),
        )),
        _ => steps.push(step(
            "Connecting",
            "ok",
            "It connected directly. Being on the same computer, that says nothing about your router.".into(),
        )),
    }
    let mut control = handle.control.clone();
    let asked = async {
        let mut stream =
            control.open_stream(server, StreamProtocol::new(PROTO_HTTP)).await.map_err(|e| e.to_string())?;
        probe(&mut stream, "/api/v2/health").await.map_err(|e| e.to_string())
    };
    match timeout(Duration::from_secs(30), asked).await {
        Ok(Ok(code)) if (200..300).contains(&code) => steps.push(step(
            "A request",
            "ok",
            format!("The server answered a request over the connection ({code}), and treated it as coming from away from home."),
        )),
        Ok(Ok(code)) => steps.push(step("A request", "fail", format!("The server answered the request with {code}."))),
        Ok(Err(e)) => steps.push(step(
            "A request",
            "fail",
            format!("The server was reached, but a request over the connection failed: {e}"),
        )),
        Err(_) => steps.push(step("A request", "fail", "The server was reached, but a request over the connection didn't finish in time.".into())),
    }
    Tested { reference, steps }
}

/// Asks one relay what it allows, from a node of its own and with a key made for the purpose. Nothing is registered
/// and nobody else is contacted.
pub async fn relay_check(text: &str, reference: u64, local: bool) -> RelayChecked {
    let no = |error: String| RelayChecked { reference, ok: false, error, allows: String::new() };
    let (addr, relay) = match parse_relay_addr(text) {
        Ok(found) => found,
        Err(words) => return no(words.into()),
    };
    let none = Layers { dht: false, relay: false, hole_punch: false, port_map: false, ipv6: false };
    let node = match Node::start(NodeConfig {
        keypair: Keypair::generate_ed25519(),
        listen: Vec::new(),
        layers: none,
        static_relays: Vec::new(),
        local,
    }) {
        Ok(node) => node,
        Err(e) => return no(e),
    };
    let handle = node.handle();
    if let Err(e) = handle.dial(addr, relay, Duration::from_secs(20)).await {
        return no(format!("The relay couldn't be reached: {e}"));
    }
    let mut control = handle.control.clone();
    let asked = async {
        let mut stream = control.open_stream(relay, StreamProtocol::new(PROTO_RELAY_INFO)).await.ok()?;
        read_message::<_, Offer>(&mut stream, SMALL).await.ok()
    };
    let Some(offer) = timeout(Duration::from_secs(15), asked).await.ok().flatten() else {
        return no(
            "Something answered at that address, but it isn't a WittyRelay (it didn't say what it allows).".into()
        );
    };
    // Whether it takes registrations is learnt from the program that answers: given a moment to say.
    for _ in 0..30 {
        if handle.status.read(|s| s.registrars.contains(&relay)) {
            return RelayChecked { reference, ok: true, error: String::new(), allows: offer.cleaned().words() };
        }
        sleep(Duration::from_millis(100)).await;
    }
    no("That relay says what it allows, but takes no registrations: it is another server's community relay, not a WittyRelay.".into())
}
