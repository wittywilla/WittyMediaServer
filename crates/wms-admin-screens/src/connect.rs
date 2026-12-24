// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reaching the server away from home: remote access, and private connections between the server and its devices.

use serde_json::json;
use witty_client_api::types::{
    AccountList, P2pAttemptList, P2pDeviceList, P2pSettingsView, P2pStatus, RemoteView, SecurityReport, Settings,
};
use witty_screens::{Item, Page, Props, Section};
use wms_screens::Ask;
use wms_words::{counted, isolate};

use crate::{
    Fault, Listing,
    backend::{Backend, Read, get},
    confirm_form, fault_page,
    parts::*,
};

const ID: &str = "admin-connect";
const TITLE: &str = "Remote access";

/// How the server is reached from outside, in the words the setting keeps.
const METHODS: [(&str, &str); 6] = [
    ("", "Not chosen yet"),
    ("tailscale", "A mesh VPN"),
    ("netbird", "A self-hosted mesh VPN"),
    ("router", "The router passes a port on"),
    ("proxy", "Behind a reverse proxy"),
    ("vps", "Through a rented server"),
];

/// What the server does about encryption.
const HTTPS: [(&str, &str); 3] = [
    ("off", "None: only the home port"),
    ("acme", "A free certificate, fetched automatically"),
    ("cert", "A certificate you already have"),
];

/// The connect page: remote access, then private connections.
pub(crate) async fn page(backend: &dyn Backend, ask: &Ask) -> Page {
    let remote: Result<RemoteView, Fault> = get(backend, &ask.viewer, Read::Remote).await;
    let private: Result<P2pSettingsView, Fault> = get(backend, &ask.viewer, Read::P2pSettings).await;
    // Neither: the page says so, once.
    if let (Err(a), Err(_)) = (&remote, &private) {
        return fault_page(ID, TITLE, "globe", a, "Remote access isn't available on this server.");
    }
    let mut s = vec![text(
        "about",
        "body",
        "Use the server away from home: through the internet, or privately between the server and your own devices.",
    )];
    s.extend(confirm_form(ask, "Making an invitation for an administrator, turning off lockouts and getting a new key ask for your password first."));
    let mut parts_list = Vec::new();
    match &remote {
        Ok(r) => parts_list.push(("remote", "Remote access", remote_tab(r))),
        Err(f) => parts_list.push((
            "remote",
            "Remote access",
            vec![notice("remote-off", "warning", "Not available on this server", f.words())],
        )),
    }
    match &private {
        Ok(p) => parts_list.push(("private", "Private connections", private_tab(p))),
        Err(f) => parts_list.push((
            "private",
            "Private connections",
            vec![notice("private-off", "warning", "Not available on this server", f.words())],
        )),
    }
    s.push(tabs("parts", parts_list));
    document(ID, TITLE, "globe", s)
}

/// Remote access: how it stands, its settings and the checks.
fn remote_tab(r: &RemoteView) -> Vec<Section> {
    let tone = match word(&r.standing.level).as_str() {
        "good" => "success",
        "waiting" => "warning",
        _ => "danger",
    };
    let mut s = vec![notice("remote-verdict", tone, &r.standing.subject, &r.standing.summary)];
    if let Some(w) = &r.standing.warning {
        s.push(notice("remote-warning", "warning", "Be careful", w));
    }
    if let Some(e) = &r.error {
        s.push(notice("remote-error", "danger", "Something went wrong", e));
    }
    s.push(list("remote-status", "How it stands", "server.remoteStatus", json!({}), ""));
    s.push(row(
        "remote-tools",
        vec![
            button("remote-check", "Check that it works", "admin.remote.check", json!({}), "", "primary"),
            button("remote-router", "Look for the router", "admin.remote.router", json!({}), "", "secondary"),
            button(
                "remote-certificate",
                "Get the certificate now",
                "admin.remote.certificate",
                json!({}),
                "Ask for a certificate now?",
                "secondary",
            ),
            button(
                "remote-lockouts",
                "Let locked-out people try again",
                "admin.remote.clearLockouts",
                json!({}),
                "Lift every lockout from too many wrong passwords?",
                "secondary",
            ),
        ],
    ));
    s.push(list("remote-signins", "Signing in", "server.remoteSignIns", json!({}), ""));
    // Answers of the checks above appear here.
    s.push(heading("remote-settings-heading", "Settings"));
    s.push(form(
        "remote-settings",
        "",
        "admin.remote.change",
        "",
        "Save",
        vec![list("remote-settings-rows", "", "server.remoteSettings", json!({}), "")],
    ));
    s.push(heading("remote-test-heading", "Try it from outside"));
    s.push(form(
        "remote-test",
        "",
        "admin.remote.test",
        "",
        "Make a test link",
        vec![list("remote-test-rows", "", "server.remoteTest", json!({}), "")],
    ));
    s
}

/// Private connections: how they stand, the settings, the devices and invitations.
fn private_tab(p: &P2pSettingsView) -> Vec<Section> {
    let mut s = Vec::new();
    if let Some(e) = &p.error {
        s.push(notice("p2p-error", "danger", "Private connections have a problem", e));
    }
    s.push(list("p2p-status", "How they stand", "server.p2pStatus", json!({}), ""));
    s.push(row(
        "p2p-tools",
        vec![
            button("p2p-check", "Check them", "admin.p2p.check", json!({}), "", "primary"),
            button(
                "p2p-rotate",
                "Make a new server key",
                "admin.p2p.rotate",
                json!({}),
                "Make a new key for this server? Every device has to be connected again.",
                "secondary",
            ),
        ],
    ));
    s.push(heading("p2p-devices-heading", "Devices"));
    s.push(list("p2p-devices", "", "server.p2pDevices", json!({}), "No device is connected privately yet."));
    s.push(heading("p2p-invite-heading", "Connect a device"));
    s.push(form(
        "p2p-invite",
        "",
        "admin.p2p.invite",
        "",
        "Make an invitation",
        vec![list("p2p-invite-rows", "", "server.p2pInvite", json!({}), "")],
    ));
    s.push(form(
        "p2p-add",
        "Add a device by its key",
        "admin.p2p.addDevice",
        "",
        "Add it",
        vec![list("p2p-add-rows", "", "server.p2pAddDevice", json!({}), "")],
    ));
    s.push(form(
        "p2p-join",
        "A code from a device",
        "admin.p2p.join",
        "",
        "Use the code",
        vec![list("p2p-join-rows", "", "server.p2pJoin", json!({}), "")],
    ));
    s.push(heading("p2p-settings-heading", "Settings"));
    s.push(form(
        "p2p-settings",
        "",
        "admin.p2p.settings",
        "",
        "Save",
        vec![list("p2p-settings-rows", "", "server.p2pSettings", json!({}), "")],
    ));
    s.push(heading("p2p-attempts-heading", "Recent tries to connect"));
    s.push(list("p2p-attempts", "", "server.p2pAttempts", json!({}), "Nobody has tried lately."));
    s
}

/// A row for a number of the settings that is kept as one.
fn setting(id: &str, title: &str, about: &str, control: witty_screens::Control) -> Item {
    with_control(item(id, title, about), control)
}

/// How safe signing in is, now that anyone on the internet may try.
fn sign_ins(r: &SecurityReport, settings: &Settings) -> Vec<Item> {
    let some = |n: i32| u64::try_from(n).ok().filter(|n| *n > 0);
    let mut rows = Vec::new();
    for (n, w) in r.weak_accounts.iter().filter(|w| !w.unknown).enumerate() {
        let about = if w.admin {
            "An administrator with a weak password. Anyone on the internet can try to guess it: choose a longer one."
        } else {
            "This account's password is weak."
        };
        rows.push(item(&format!("weak-{n}"), &isolate(&w.name), about));
    }
    if r.weak_accounts.iter().any(|w| w.unknown) {
        let names: Vec<String> = r.weak_accounts.iter().filter(|w| w.unknown).map(|w| isolate(&w.name)).collect();
        rows.push(item("unjudged", "Passwords nobody has checked yet", &names.join(", ")));
    }
    if let Some(n) = some(r.admins_without_two_factor) {
        let title = counted(
            "{count} administrator signs in with a password only",
            "{count} administrators sign in with a password only",
            n,
        );
        rows.push(item(
            "no-codes",
            &title,
            "A code from an authenticator app keeps others out even when they know the password.",
        ));
    }
    if settings.profiles_away && word(&settings.sign_in_screen) == "profiles" {
        let about = "Anyone who finds this server sees everyone's names on its sign-in screen.";
        rows.push(item("profiles-away", "Profiles are shown away from home", about));
    }
    rows.push(fact("refused", "Sign-ins refused in the last day", &r.refused_lately.to_string()));
    for (n, l) in r.lockouts.iter().enumerate() {
        let who = l.name.as_deref().or(l.address.as_deref()).unwrap_or_default();
        let tries = counted("{count} wrong try", "{count} wrong tries", u64::try_from(l.tries).unwrap_or(0));
        rows.push(item(
            &format!("lockout-{n}"),
            &isolate(who),
            &format!("Locked out until {} · {tries}", when(&l.until)),
        ));
    }
    rows
}

/// The rows of one of the connect page's lists.
pub(crate) async fn items(backend: &dyn Backend, ask: &Ask, kind: &str, _source: &Props) -> Result<Listing, Fault> {
    let v = &ask.viewer;
    Ok(match kind {
        "server.remoteStatus" => {
            let r: RemoteView = get(backend, v, Read::Remote).await?;
            let mut rows = Vec::new();
            if !r.public_url.is_empty() {
                rows.push(fact("public", "Address away from home", &isolate(&r.public_url)));
            }
            rows.push(fact("home", "At home", &r.standing.home));
            rows.push(fact("away", "Away", &r.standing.away));
            for (n, route) in r.routes.iter().enumerate() {
                let mut it = item(&format!("route-{n}"), &route.label, &isolate(&route.urls.join(", ")));
                it.trailing = word(&route.state);
                if let Some(d) = &route.detail {
                    it.subtitle = format!("{} · {d}", it.subtitle);
                }
                rows.push(it);
            }
            let h = &r.https;
            rows.push(fact(
                "https",
                "Encrypted port",
                &if h.running {
                    format!("Open on port {}", h.port)
                } else {
                    h.error.clone().unwrap_or_else(|| "Closed".into())
                },
            ));
            if let Some(c) = &h.certificate {
                rows.push(item(
                    "certificate",
                    "Certificate",
                    &format!(
                        "{} · from {} · {}{}",
                        isolate(&c.names.join(", ")),
                        isolate(&c.issuer),
                        match u64::try_from(c.days_left) {
                            Ok(days) => counted("{count} day left", "{count} days left", days),
                            Err(_) => "not valid any more".into(),
                        },
                        if c.self_signed { " · made by this server" } else { "" }
                    ),
                ));
            }
            if r.mapping.on {
                let state = if r.mapping.working {
                    r.mapping.external_ip.as_deref().map_or_else(|| "Working".into(), isolate)
                } else {
                    r.mapping.error.clone().unwrap_or_else(|| "Not working".into())
                };
                rows.push(fact("mapping", "Port opened on the router", &state));
            }
            if let Some(router) = &r.router {
                rows.push(fact(
                    "router",
                    "Router",
                    &if router.found {
                        "Found".to_owned()
                    } else {
                        router.error.clone().unwrap_or_else(|| "Not found".into())
                    },
                ));
            }
            for (n, vpn) in r.vpns.iter().enumerate() {
                rows.push(fact(&format!("vpn-{n}"), &isolate(&vpn.kind), &isolate(&vpn.ip)));
            }
            for (n, note) in r.notices.iter().enumerate() {
                rows.push(item(
                    &format!("note-{n}"),
                    if word(&note.level) == "warn" { "Be careful" } else { "Note" },
                    &note.text,
                ));
            }
            rows.into()
        }
        "server.remoteSettings" => {
            let s = get::<RemoteView>(backend, v, Read::Remote).await?.settings;
            vec![
                setting(
                    "enabled",
                    "Allow use away from home",
                    "Off: the server only answers at home",
                    switch("enabled", s.enabled),
                ),
                setting(
                    "method",
                    "How you reach it",
                    "Tells the server what to check",
                    select("method", &s.method, &METHODS),
                ),
                setting(
                    "publicUrl",
                    "Address away from home",
                    "What you type on a device away from home",
                    field("publicUrl", &s.public_url, "url", "https://media.example.com"),
                ),
                setting(
                    "httpsMode",
                    "Encryption",
                    "Away from home, use it",
                    select("httpsMode", &word(&s.https_mode), &HTTPS),
                ),
                setting(
                    "httpsPort",
                    "Encrypted port",
                    "0 lets the server choose",
                    number("httpsPort", i64::from(s.https_port), 0, 65535, ""),
                ),
                setting(
                    "domain",
                    "Domain name",
                    "For the free certificate",
                    field("domain", &s.domain, "text", "media.example.com"),
                ),
                setting(
                    "email",
                    "Contact email",
                    "For the certificate's issuer",
                    field("email", &s.email, "text", "you@example.com"),
                ),
                setting(
                    "acceptTerms",
                    "I accept the certificate issuer's terms",
                    "Needed for the free certificate",
                    switch("acceptTerms", s.accept_terms),
                ),
                setting(
                    "certFile",
                    "Certificate file",
                    "For a certificate you already have",
                    field("certFile", &s.cert_file, "text", ""),
                ),
                setting("keyFile", "Key file", "Its private key", field("keyFile", &s.key_file, "text", "")),
                setting(
                    "portMapping",
                    "Open the port on the router by itself",
                    "Asks the router; not every router allows it",
                    switch("portMapping", s.port_mapping),
                ),
                setting(
                    "externalPort",
                    "Port on the router",
                    "0 uses the same as the server",
                    number("externalPort", i64::from(s.external_port), 0, 65535, ""),
                ),
                setting(
                    "allowPlainAway",
                    "Allow unencrypted use away from home",
                    "Anyone on the way can read it. Only for a VPN or a proxy you trust",
                    switch("allowPlainAway", s.allow_plain_away),
                ),
                setting(
                    "maxHeight",
                    "Tallest picture away from home",
                    "0 sets no limit",
                    number("maxHeight", i64::from(s.max_height), 0, 2160, "lines"),
                ),
                setting(
                    "maxBitrate",
                    "Most data away from home",
                    "Such as 4M. Empty sets no limit",
                    field("maxBitrate", &s.max_bitrate, "text", "4M"),
                ),
                setting(
                    "trustedProxies",
                    "Proxies to trust",
                    "Addresses of proxies in front of the server, separated by commas",
                    field("trustedProxies", &s.trusted_proxies, "text", ""),
                ),
                setting(
                    "homeNets",
                    "Home networks",
                    "Extra addresses that count as home",
                    field("homeNets", &s.home_nets, "text", ""),
                ),
                setting(
                    "awayNets",
                    "Away networks",
                    "Addresses that count as away",
                    field("awayNets", &s.away_nets, "text", ""),
                ),
            ]
            .into()
        }
        "server.remoteSignIns" => {
            let r: SecurityReport = get(backend, v, Read::Security).await?;
            let settings: Settings = get(backend, v, Read::Settings).await?;
            sign_ins(&r, &settings).into()
        }
        "server.remoteTest" => {
            let r: RemoteView = get(backend, v, Read::Remote).await?;
            let mut rows = vec![with_control(
                item("address", "Address to test", "Leave empty to use the address away from home"),
                field("address", "", "url", &r.public_url),
            )];
            if let Some(t) = &r.test {
                rows.push(item("link", "A test link is waiting", &isolate(&t.url)));
                if let Some(hit) = &t.hit {
                    rows.push(fact("hit", "It was opened", &format!("{} from {}", when(&hit.at), isolate(&hit.ip))));
                }
            }
            if let Some(p) = &r.last_proof {
                rows.push(fact("proof", "Last reached from outside", &when(&p.at)));
            }
            rows.into()
        }
        "server.p2pStatus" => {
            let st: P2pStatus = get(backend, v, Read::P2pStatus).await?;
            let mut rows = vec![fact("running", "Running", yes(st.running))];
            if let Some(id) = &st.server_id {
                rows.push(fact("id", "This server's key", &isolate(id)));
            }
            for (n, a) in st.addrs.iter().enumerate() {
                rows.push(fact(&format!("addr-{n}"), "Address", &isolate(a)));
            }
            if let Some(verdict) = &st.verdict {
                rows.push(item("verdict", &verdict.title, &verdict.detail));
            }
            rows.push(fact("direct", "Streams direct", &st.counters.streams_direct.to_string()));
            rows.push(fact("relayed", "Streams through a relay", &st.counters.streams_relayed.to_string()));
            for c in &st.steps {
                let mut it = item(&format!("step-{}", c.id), &c.title, &c.detail);
                it.trailing = word(&c.state);
                rows.push(it);
            }
            rows.into()
        }
        "server.p2pDevices" => {
            let d: P2pDeviceList = get(backend, v, Read::P2pDevices).await?;
            d.devices
                .iter()
                .map(|d| {
                    let mut bits = vec![isolate(&d.platform)];
                    bits.push(
                        match d.path.as_deref() {
                            Some("local") => "connected on the same network",
                            Some("direct") => "connected directly",
                            Some("relayed") => "connected through a relay",
                            Some("trying") => "trying to connect",
                            _ => "offline",
                        }
                        .into(),
                    );
                    if let Some(a) = &d.account {
                        bits.push(format!("signs in as {}", isolate(a)));
                    }
                    if let Some(seen) = &d.last_seen {
                        bits.push(format!("seen {}", when(seen)));
                    }
                    if d.pending {
                        bits.push("waiting to connect".into());
                    }
                    bits.extend(d.why.clone());
                    let mut it = item(&d.id, &isolate(&d.name), &bits.join(" · "));
                    it.trailing = if d.mine { "Yours".into() } else { String::new() };
                    with_actions(
                        it,
                        vec![(
                            "remove",
                            "Remove",
                            command(
                                "admin.p2p.removeDevice",
                                json!({"id": d.id}),
                                "Remove this device? It has to be connected again to come back.",
                            ),
                        )],
                    )
                })
                .collect::<Vec<_>>()
                .into()
        }
        "server.p2pInvite" => {
            let accounts: AccountList = get(backend, v, Read::Accounts).await?;
            let mut options: Vec<(String, String)> = vec![(String::new(), "Your own profile".into())];
            options.extend(
                accounts
                    .accounts
                    .iter()
                    .filter(|a| matches!(word(&a.role).as_str(), "kids" | "guest"))
                    .map(|a| (a.id.clone(), isolate(&a.name))),
            );
            let options: Vec<(&str, &str)> = options.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
            let mut rows = vec![with_control(
                item("user", "Who signs in on it", "Your own profile, or one you look after"),
                select("user", "", &options),
            )];
            if v.is_admin() {
                rows.push(with_control(
                    item("password", "Your password", "Needed to make an invitation for an administrator"),
                    password("password", false, "current-password"),
                ));
                if v.account.two_factor {
                    rows.push(with_control(
                        item("code", "Your sign-in code", "From your authenticator"),
                        sign_in_code("code"),
                    ));
                }
            }
            rows.into()
        }
        "server.p2pAddDevice" => vec![
            with_control(item("id", "The device's key", "The long text its app shows"), field("id", "", "text", "")),
            with_control(item("name", "A name for it", "Optional"), field("name", "", "text", "")),
            with_control(
                item("platform", "What it is", "Such as ios, android or tv"),
                field("platform", "", "text", ""),
            ),
        ]
        .into(),
        "server.p2pJoin" => {
            let mut rows = vec![with_control(
                item("joinCode", "The code on the device", "Shown on the device that wants to connect"),
                field("joinCode", "", "text", ""),
            )];
            if v.is_admin() {
                rows.push(with_control(
                    item("password", "Your password", "Needed when the device signs in as an administrator"),
                    password("password", false, "current-password"),
                ));
            }
            rows.into()
        }
        "server.p2pSettings" => {
            let view: P2pSettingsView = get(backend, v, Read::P2pSettings).await?;
            let s = &view.settings;
            let mut rows = vec![
                setting(
                    "enabled",
                    "Allow private connections",
                    "Off: no device connects this way",
                    switch("enabled", s.enabled),
                ),
                setting("port", "Port", "0 lets the server choose", number("port", i64::from(s.port), 0, 65535, "")),
                setting("dht", "Find devices through the public directory", "Layer one", switch("dht", s.layers.dht)),
                setting("relay", "Use relays when no direct way works", "Layer two", switch("relay", s.layers.relay)),
                setting(
                    "holePunch",
                    "Try to connect directly through routers",
                    "Layer three",
                    switch("holePunch", s.layers.hole_punch),
                ),
                setting("portMap", "Open a port on the router", "Layer four", switch("portMap", s.layers.port_map)),
                setting("ipv6", "Use IPv6", "Layer five", switch("ipv6", s.layers.ipv6)),
                setting(
                    "devicesOnly",
                    "Only listed devices",
                    "Refuse a device that is not in the list",
                    switch("devicesOnly", s.devices_only),
                ),
                setting(
                    "relayKbps",
                    "Most data through a relay",
                    "In kilobits a second; 0 sets none",
                    number("relayKbps", i64::from(s.relay_kbps), 0, 1_000_000, "kbps"),
                ),
                setting(
                    "relayOn",
                    "Relay for friends' servers",
                    "Only for servers you gave a relay code",
                    switch("relayOn", s.relay_on),
                ),
                setting(
                    "shareKbps",
                    "Most data through this relay",
                    "In kilobits a second; 0 sets none",
                    number("shareKbps", i64::from(s.share_kbps), 0, 1_000_000, "kbps"),
                ),
                setting(
                    "shareMaxHeight",
                    "Tallest picture through this relay",
                    "Lines; 0 sets none",
                    number("shareMaxHeight", i64::from(s.share_max_height), 0, 4320, "lines"),
                ),
                setting(
                    "staticRelays",
                    "Relays of your own",
                    "Addresses separated by commas",
                    field("staticRelays", &s.static_relays.join(", "), "text", ""),
                ),
            ];
            if !view.third_parties.is_empty() {
                for (n, t) in view.third_parties.iter().enumerate() {
                    rows.push(item(&format!("third-{n}"), &format!("{} · {}", t.layer, isolate(&t.who)), &t.sees));
                }
                rows.push(setting(
                    "accept",
                    "I understand who sees what",
                    "Needed to turn private connections on",
                    switch("accept", false),
                ));
            }
            rows.into()
        }
        "server.p2pAttempts" => {
            let a: P2pAttemptList = get(backend, v, Read::P2pAttempts).await?;
            a.attempts
                .iter()
                .enumerate()
                .map(|(n, t)| {
                    let who = isolate(t.name.as_ref().unwrap_or(&t.short));
                    let how = match word(&t.kind).as_str() {
                        "invite" => "an invitation",
                        "code" => "a code",
                        _ => "a connection",
                    };
                    let mut bits = vec![when(&t.at)];
                    if t.count > 1 {
                        bits.push(format!("{} times", t.count));
                    }
                    if !t.ok {
                        bits.extend(t.title.clone().filter(|_| t.reason.is_some()).map(|s| format!("Stopped at: {s}")));
                        bits.extend(t.reason.clone().or_else(|| t.title.clone()));
                    }
                    let mut it = item(&format!("try-{n}"), &format!("{who} tried {how}"), &bits.join(" · "));
                    it.trailing = if t.ok { "Worked".into() } else { "Failed".into() };
                    it
                })
                .collect::<Vec<_>>()
                .into()
        }
        _ => Vec::<Item>::new().into(),
    })
}
