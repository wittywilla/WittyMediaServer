// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Private connections away from home: the owner's choices, the devices on the list, invites and codes.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use http::StatusCode;
use wms_api::{Outcome, Problem, server::P2pApi};
use wms_core as core;
use wms_p2p as p2p;
use wms_words::isolate;

use super::{unavailable, *};
use crate::{App, Caller};

/// An error from the area, as the contract says it.
fn failed(error: p2p::Error) -> Problem {
    let words = error.to_string();
    match error {
        p2p::Error::NotFound => Problem::not_found(),
        p2p::Error::Invalid { field, .. } => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
                .detail(words)
                .field(field)
        }
        p2p::Error::NeedsAccept(_) => {
            Problem::new(StatusCode::BAD_REQUEST, "accept_needed", "That needs to be accepted first")
                .detail(words)
                .field("/accept")
        }
        p2p::Error::Conflict(_) => {
            Problem::new(StatusCode::CONFLICT, "conflict", "That can't be done now").detail(words)
        }
        p2p::Error::Off => Problem::new(StatusCode::CONFLICT, "p2p_off", "Private connections are off").detail(words),
        p2p::Error::Busy { wait, .. } => {
            Problem::new(StatusCode::TOO_MANY_REQUESTS, "too_many_tries", "Too many tries")
                .detail(words)
                .retry_after(wait)
        }
        p2p::Error::Helper(_) => {
            tracing::warn!(target: "p2p", %words, "the connection helper could not do what was asked");
            Problem::new(StatusCode::BAD_GATEWAY, "helper_failed", "The connection helper couldn't do that")
                .detail(words)
        }
        p2p::Error::Database(_) | p2p::Error::Kept(_) | p2p::Error::Crypto(_) => Problem::internal(&words),
    }
}

fn admin_only() -> Problem {
    Problem::forbidden().detail("Only an administrator can do that.")
}

fn layers(l: p2p::Layers) -> P2pLayers {
    P2pLayers { dht: l.dht, relay: l.relay, hole_punch: l.hole_punch, port_map: l.port_map, ipv6: l.ipv6 }
}

fn layers_of(l: P2pLayers) -> p2p::Layers {
    p2p::Layers { dht: l.dht, relay: l.relay, hole_punch: l.hole_punch, port_map: l.port_map, ipv6: l.ipv6 }
}

fn settings(s: p2p::Settings) -> P2pSettings {
    P2pSettings {
        enabled: s.enabled,
        port: s.port.into(),
        layers: layers(s.layers),
        devices_only: s.devices_only,
        relay_kbps: number32(s.relay_kbps),
        invite_files: s.invite_files,
        invite_asks: s.invite_asks,
        relay_on: s.relay_on,
        static_relays: s.static_relays,
        public_relay: s.public_relay,
        share_kbps: number32(s.share_kbps),
        share_max_height: number32(s.share_max_height),
    }
}

fn own_relay(r: p2p::RelayView) -> P2pOwnRelay {
    P2pOwnRelay {
        id: r.relay.id,
        places: r.relay.places,
        port: r.relay.port.into(),
        state: match r.state.as_str() {
            "ok" => P2pRelayState::Ok,
            "fail" => P2pRelayState::Fail,
            "off" => P2pRelayState::Off,
            _ => P2pRelayState::Wait,
        },
        error: Some(r.error).filter(|e| !e.is_empty()),
        allows: Some(r.allows).filter(|a| !a.is_empty()),
        public: r.relay.public.then(|| public_use(r.public.unwrap_or_default())),
    }
}

fn some(text: String) -> Option<String> {
    Some(text).filter(|t| !t.is_empty())
}

fn public_use(u: p2p::control::PublicUse) -> P2pPublicUse {
    P2pPublicUse {
        chosen: u.chosen,
        name: some(u.name),
        region: some(u.region),
        contact: some(u.contact),
        rules: some(u.rules),
        privacy: some(u.privacy),
        message: some(u.message),
        used_mb: u.used_mb,
        most_mb: u.most_mb,
        slow_kbps: u.slow_kbps,
        introductions: u.introductions,
        until: (u.until > 0).then(|| when(u.until)),
    }
}

fn public_relay(r: p2p::public::Listed) -> P2pPublicRelay {
    let e = r.entry;
    P2pPublicRelay {
        id: r.id,
        code: e.code,
        name: e.name,
        region: some(e.region),
        contact: some(e.contact),
        rules: some(e.rules),
        privacy: some(e.privacy),
    }
}

/// The contract keeps these to a million, so nothing is lost.
fn number32(v: u32) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX)
}

fn unsigned<T: TryFrom<i32>>(v: i32) -> Result<T, Problem> {
    T::try_from(v).map_err(|_| {
        Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
    })
}

/// Who is contacted when each switch is on, in plain words. Shown beside the switches.
fn third_parties(s: &p2p::Settings) -> Vec<P2pThirdParty> {
    let mut out = Vec::new();
    let mut add = |layer: &str, who: &str, sees: &str| {
        out.push(P2pThirdParty { layer: layer.into(), who: who.into(), sees: sees.into() });
    };
    if s.layers.dht {
        add(
            "dht",
            "Computers that keep a public address book, so your devices can find this server",
            "This server's connection ID and its public IP address",
        );
    }
    if s.layers.relay {
        add(
            "relay",
            "The relays this server uses: public ones, and any you add",
            "That this server is online, its IP address, and how much a connection carries. Never what it carries",
        );
    }
    if s.layers.relay && s.public_relay {
        add(
            "publicRelay",
            "The two nearest free relays, and at first a few more of them to find the nearest",
            "This server's connection ID and IP address, those of your devices, and how much passes through. Never its name or what you watch",
        );
    }
    if s.layers.hole_punch {
        add(
            "holePunch",
            "Your own device, when it connects through a relay",
            "Each other's public IP addresses, to make a direct connection",
        );
    }
    if s.layers.port_map {
        add("portMap", "Your router", "That this computer asks for its port to be forwarded");
    }
    if s.layers.ipv6 {
        add("ipv6", "Your router", "That this computer asks for its IPv6 port to be opened");
    }
    for relay in &s.static_relays {
        add("relay", relay, "That this server is online, and its IP address");
    }
    out
}

fn seconds_since(at: i64) -> String {
    when(at)
}

fn device(d: p2p::DeviceView, names: &[(i64, String)], with_account: bool) -> P2pDevice {
    let id = d.device;
    let how = if id.how == "invite" { P2pHow::Invite } else { P2pHow::SignedIn };
    let account =
        with_account.then(|| names.iter().find(|(n, _)| *n == id.account_id).map(|(_, n)| n.clone())).flatten();
    P2pDevice {
        id: id.id,
        account_id: id.account_id.to_string(),
        account,
        name: id.name,
        platform: id.platform,
        how,
        created_at: when(id.created_at),
        last_seen: (id.last_seen > 0).then(|| seconds_since(id.last_seen)),
        last_path: Some(id.last_path).filter(|p| !p.is_empty()),
        connected: d.connected,
        path: Some(d.way.to_owned()),
        pending: d.pending,
        why: Some(d.why).filter(|w| !w.is_empty()).or_else(|| {
            (d.way == "offline" && !d.pending).then(|| "Its app isn't connected from away just now.".into())
        }),
        mine: d.mine,
    }
}

fn check(c: p2p::describe::Check) -> P2pCheck {
    let state = match c.state {
        p2p::describe::Say::Ok => P2pCheckState::Ok,
        p2p::describe::Say::Warn => P2pCheckState::Warn,
        p2p::describe::Say::Fail => P2pCheckState::Fail,
        p2p::describe::Say::Off => P2pCheckState::Off,
    };
    P2pCheck {
        id: c.id.into(),
        title: c.title.into(),
        state,
        detail: c.detail,
        next: Some(c.next).filter(|n| !n.is_empty()),
    }
}

fn verdict(v: p2p::describe::Verdict) -> P2pVerdict {
    let state = match v.state {
        "ok" => P2pVerdictState::Ok,
        "warn" => P2pVerdictState::Warn,
        "wait" => P2pVerdictState::Wait,
        _ => P2pVerdictState::Fail,
    };
    P2pVerdict { state, title: v.title, detail: v.detail, todo: v.todo }
}

fn count(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

impl App {
    fn p2p_service(&self) -> Result<&p2p::Service, Problem> {
        self.p2p.as_ref().ok_or_else(|| unavailable("Private connections away from home aren't part of this server."))
    }

    async fn server_name(&self) -> Result<String, Problem> {
        Ok(self.core.settings().await.map_err(problem)?.server_name)
    }

    async fn settings_view(&self, service: &p2p::Service, error: Option<String>) -> Result<P2pSettingsView, Problem> {
        let current = service.settings().await.map_err(failed)?;
        let server_id = service.server_id().await.map_err(failed)?.filter(|_| service.running());
        let third_parties = third_parties(&current);
        Ok(P2pSettingsView { settings: settings(current), running: service.running(), server_id, error, third_parties })
    }

    /// The profile a device will sign in as: their own, or a kids' or guest profile they look after. An administrator's
    /// profile needs their password again.
    async fn pairing_target(
        &self,
        caller: &Caller,
        user_id: Option<&str>,
        password: Option<&witty_client_api::Secret>,
        two_factor_code: Option<String>,
    ) -> Result<core::Account, Problem> {
        let viewer = caller.viewer()?;
        viewer.may(core::Feature::Away).map_err(problem)?;
        if !viewer.account.role.is_adult() {
            return Err(Problem::forbidden().detail("Only an adult's profile can invite a device."));
        }
        let wanted = match user_id.filter(|u| !u.is_empty() && *u != "0") {
            None => viewer.account.id,
            Some(id) => number(id)?,
        };
        let target = if wanted == viewer.account.id {
            viewer.account.clone()
        } else {
            let looked_after = self.core.accounts(viewer).await.map_err(problem)?;
            let found = looked_after.into_iter().find(|a| a.id == wanted).ok_or_else(Problem::not_found)?;
            if !matches!(found.role, core::Role::Kids | core::Role::Guest) {
                return Err(
                    Problem::forbidden().detail("A device can sign in as your own profile or one you look after.")
                );
            }
            found
        };
        if target.role == core::Role::Admin {
            let Some(password) = password else {
                return Err(Problem::new(StatusCode::FORBIDDEN, "confirm_needed", "Your password is needed again")
                    .detail("A device that signs in as an administrator takes the administrator's password again.")
                    .field("/password"));
            };
            let confirmed =
                self.core.confirm(viewer, text(password.clone()), two_factor_code, caller.origin.address).await;
            confirmed.map_err(problem)?;
        }
        Ok(target)
    }
}

/// Who makes an invitation, from which device, and for whom.
fn maker(caller: &Caller, account: i64) -> Result<p2p::Maker, Problem> {
    let viewer = caller.viewer()?;
    let device = caller.device_key.clone().unwrap_or_default();
    Ok(p2p::Maker { by: viewer.account.id, session: viewer.session, device, account })
}

fn invitation(i: p2p::invitations::Listed, names: &[core::Account]) -> P2pInvitation {
    let name = |id: i64| {
        let of = names.iter().find(|a| a.id == id);
        of.map(|a| a.display_name.clone().unwrap_or_else(|| a.name.clone())).unwrap_or_default()
    };
    let device = |a: p2p::invitations::Arrival| P2pInvitationDevice {
        id: a.device,
        name: a.name,
        platform: a.platform,
        at: when(a.at),
    };
    let used = u32::try_from(i.devices.len()).unwrap_or(u32::MAX);
    P2pInvitation {
        id: i.id,
        way: match i.way {
            p2p::Way::Link => P2pWay::Link,
            p2p::Way::Code => P2pWay::Code,
            p2p::Way::File => P2pWay::File,
            p2p::Way::Tv => P2pWay::Tv,
        },
        name: i.name,
        user: name(i.account_id),
        by: name(i.made_by),
        made_at: when(i.made_at),
        until: when(i.expires_at),
        uses: number32(i.uses),
        used: number32(used),
        asks: i.asks,
        state: if used >= i.uses {
            P2pInvitationState::Used
        } else if i.expires_at < now() {
            P2pInvitationState::Expired
        } else {
            P2pInvitationState::Open
        },
        others: number32(i.others),
        devices: i.devices.into_iter().map(device).collect(),
        waiting: i.waiting.into_iter().map(device).collect(),
    }
}

/// What a file is called: the server's name, as far as every system takes it.
fn file_name(server: &str) -> String {
    let plain: String = server
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_') { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let short: String = plain.chars().take(60).collect();
    format!("{}.wittyrelay", if short.is_empty() { "Invitation" } else { short.trim_end() })
}

impl App {
    /// Every sign-in that was used from a device ends with it.
    async fn sign_out_removed(&self, by: i64, removed: &[p2p::Device]) -> Result<(), Problem> {
        for device in removed {
            let ended = self.core.end_p2p_device(&device.id).await.map_err(super::problem)?;
            tracing::info!(
                target: "p2p", audit = true, by, owner = device.account_id, device = %device.id, ended,
                "a device was taken off the list"
            );
        }
        Ok(())
    }
}

/// What someone who isn't let in yet calls itself, as far as it goes into a notification: short, and with nothing
/// in it that is unseen or turns the words around.
fn their_words(text: &str, most: usize) -> String {
    let unseen = |c: &char| {
        c.is_control()
            || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    let kept: String = text.chars().filter(|c| !unseen(c)).take(most).collect();
    kept.trim().to_owned()
}

/// Who waits to be let in: what sort of device it says it is, where it asks from as far as the server knows, and what
/// to do about it.
fn who_waits(news: &p2p::News, profile: &str) -> String {
    let sort = match news.platform.as_str() {
        "android" => Some("An Android device"),
        "apple" | "ios" | "ipados" | "tvos" | "macos" => Some("An Apple device"),
        "windows" => Some("A Windows computer"),
        "linux" => Some("A Linux computer"),
        "desktop" => Some("A computer"),
        "web" | "browser" => Some("A web browser"),
        _ => None,
    };
    let from = news.from.parse::<std::net::IpAddr>().ok().map(|a| a.to_canonical());
    let whence = if news.relayed {
        Some("Away from home, through a relay".to_owned())
    } else {
        from.map(|a| {
            if a.is_loopback() || wms_remote::net::is_private(a) || wms_remote::net::is_link_local(a) {
                "On your home network".to_owned()
            } else {
                format!("Away from home, from {}", isolate(&a.to_string()))
            }
        })
    };
    let about: Vec<String> = sort.map(str::to_owned).into_iter().chain(whence).collect();
    let ask = format!(
        "It has an invitation for {profile}. Ask whoever holds it for the number on its screen, then let it in."
    );
    if about.is_empty() { ask } else { format!("{}\n\n{ask}", about.join(" · ")) }
}

/// Tells the administrators, and whoever made an invitation, of what came of it.
pub(crate) async fn tell_of_arrival(
    core: &core::Core,
    notes: &wms_notify::Service,
    news: p2p::News,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let accounts = core.accounts_for_server().await?;
    let to: Vec<i64> =
        accounts.iter().filter(|a| a.role == core::Role::Admin || a.id == news.made_by).map(|a| a.id).collect();
    let profile = accounts.iter().find(|a| a.id == news.account);
    let profile =
        isolate(&profile.map(|a| a.display_name.clone().unwrap_or_else(|| a.name.clone())).unwrap_or_default());
    let name = their_words(&news.device, 40);
    let device = isolate(if name.is_empty() { "A device" } else { &name });
    let (title, body) = match news.what {
        p2p::What::Waits => (format!("{device} wants to come in"), who_waits(&news, &profile)),
        p2p::What::CameIn => (
            format!("{device} came in with an invitation"),
            format!("It can now be used away from home as {profile}. If you don't know it, remove it."),
        ),
        p2p::What::AlsoHadIt => (
            "A used invitation was tried again".to_owned(),
            format!(
                "{device} has an invitation for {profile} that another device had already used. If that other device isn't who you meant, take the invitation back together with it."
            ),
        ),
    };
    let mut note = wms_notify::Note::new(wms_notify::Kind::Signins, title);
    note.body = body;
    note.link = if news.what == p2p::What::Waits { super::notifications::WAITING } else { "/settings/p2p" }.into();
    // Someone at the door, or one who has just come in: it may come over a film.
    note.urgent = true;
    notes.notes().send(&to, note, "").await?;
    Ok(())
}

impl P2pApi for App {
    async fn list_p2p_invitations(&self, caller: Caller) -> Outcome<P2pInvitationList> {
        let viewer = caller.viewer()?;
        let found = self.p2p_service()?.invitations(viewer.account.id, viewer.is_admin()).await.map_err(failed)?;
        let names = self.core.accounts_for_server().await.map_err(problem)?;
        Ok(P2pInvitationList { invitations: found.into_iter().map(|i| invitation(i, &names)).collect() }.into())
    }

    async fn end_p2p_invitations(&self, caller: Caller) -> Outcome<()> {
        let viewer = caller.viewer()?;
        let whose = (!viewer.is_admin()).then_some(viewer.account.id);
        self.p2p_service()?.end_invitations(whose).await.map_err(failed)?;
        tracing::info!(target: "p2p", audit = true, by = viewer.account.id, "the open invitations were taken back");
        Ok(().into())
    }

    async fn end_p2p_invitation(
        &self,
        caller: Caller,
        invitation_id: String,
        query: EndP2pInvitationQuery,
    ) -> Outcome<()> {
        let viewer = caller.viewer()?;
        let removed = self
            .p2p_service()?
            .end_invitation(&invitation_id, viewer.account.id, viewer.is_admin(), query.devices.unwrap_or(false))
            .await
            .map_err(failed)?;
        tracing::info!(target: "p2p", audit = true, by = viewer.account.id, "an invitation was taken back");
        self.sign_out_removed(viewer.account.id, &removed).await?;
        Ok(().into())
    }

    async fn answer_p2p_invitation(
        &self,
        caller: Caller,
        invitation_id: String,
        body: P2pInvitationAnswer,
    ) -> Outcome<()> {
        let viewer = caller.viewer()?;
        let yes = body.number.is_some();
        self.p2p_service()?
            .answer_invitation(
                &invitation_id,
                &body.device,
                body.number.as_deref(),
                viewer.account.id,
                viewer.is_admin(),
            )
            .await
            .map_err(failed)?;
        tracing::info!(target: "p2p", audit = true, by = viewer.account.id, device = %body.device, yes, "a waiting device was answered");
        Ok(().into())
    }

    async fn create_p2p_invitation_file(
        &self,
        caller: Caller,
        body: P2pInvitationFileNew,
    ) -> Outcome<P2pInvitationFile> {
        let service = self.p2p_service()?;
        let viewer = caller.viewer()?;
        // Off is said before anyone is asked for a password.
        service.require_running().map_err(failed)?;
        let target =
            self.pairing_target(&caller, body.user_id.as_deref(), body.password.as_ref(), body.two_factor_code).await?;
        service.pair_allowed(viewer.account.id).map_err(failed)?;
        let lock = match body.lock.unwrap_or(P2pFileLock::Made) {
            P2pFileLock::Made | P2pFileLock::Unknown => p2p::Lock::Made,
            P2pFileLock::Own => p2p::Lock::Own(body.file_password.map(text).unwrap_or_default()),
            P2pFileLock::None => p2p::Lock::None,
        };
        let shown = |a: &core::Account| a.display_name.clone().unwrap_or_else(|| a.name.clone());
        let made = service
            .make_file(p2p::FileWish {
                maker: maker(&caller, target.id)?,
                profile: shown(&target),
                administrator: target.role == core::Role::Admin,
                from: shown(&viewer.account),
                color: String::new(),
                name: body.name.unwrap_or_default(),
                hours: body.hours.map(unsigned).transpose()?.unwrap_or(24),
                uses: body.uses.map(unsigned).transpose()?.unwrap_or(1),
                asks: body.asks.unwrap_or(true),
                lock,
                tv: body.tv.unwrap_or(false),
            })
            .await
            .map_err(failed)?;
        tracing::info!(target: "p2p", audit = true, by = viewer.account.id, "for" = target.id, "an invitation file was made");
        Ok(P2pInvitationFile {
            id: made.id,
            file_name: file_name(&self.server_name().await?),
            file: STANDARD.encode(made.bytes).into(),
            file_password: made.password.map(Into::into),
            until: when(made.until),
        }
        .into())
    }

    async fn get_p2p(&self, caller: Caller, query: GetP2pQuery) -> Outcome<P2pInfo> {
        let service = self.p2p_service()?;
        let viewer = caller.viewer()?;
        let enrolled = query.device.map(|id| service.device(&id).is_some_and(|d| d.account_id == viewer.account.id));
        let Some(info) = service.info() else {
            return Ok(P2pInfo {
                enabled: false,
                server_id: None,
                addrs: None,
                devices_only: None,
                layers: None,
                static_relays: None,
                server_name: None,
                enrolled,
            }
            .into());
        };
        let s = info.settings;
        Ok(P2pInfo {
            enabled: true,
            server_id: Some(info.server_id),
            addrs: Some(info.addrs),
            devices_only: Some(s.devices_only),
            layers: Some(layers(s.layers)),
            static_relays: Some(s.static_relays),
            server_name: Some(self.server_name().await?),
            enrolled,
        }
        .into())
    }

    async fn list_p2p_devices(&self, caller: Caller, query: ListP2pDevicesQuery) -> Outcome<P2pDeviceList> {
        let service = self.p2p_service()?;
        let viewer = caller.viewer()?;
        let all = query.all.unwrap_or(false);
        if all && !viewer.is_admin() {
            return Err(admin_only());
        }
        let names: Vec<(i64, String)> = if all {
            let accounts = self.core.accounts(viewer).await.map_err(problem)?;
            accounts.into_iter().map(|a| (a.id, a.display_name.unwrap_or(a.name))).collect()
        } else {
            Vec::new()
        };
        let devices = service.devices(viewer.account.id, all).into_iter().map(|d| device(d, &names, all)).collect();
        Ok(P2pDeviceList { devices }.into())
    }

    async fn add_p2p_device(&self, caller: Caller, body: P2pDeviceNew) -> Outcome<P2pDevice> {
        let service = self.p2p_service()?;
        let viewer = caller.viewer()?;
        viewer.may(core::Feature::Away).map_err(problem)?;
        let name = body.name.unwrap_or_default();
        let platform = body.platform.unwrap_or_default();
        let added = service
            .add_device(viewer.account.id, &body.id, &name, &platform, caller.device_key.as_deref().unwrap_or(""))
            .await
            .map_err(failed)?;
        tracing::info!(target: "p2p", audit = true, by = viewer.account.id, device = %added.id, "a device was put on the list");
        let view = service.devices(viewer.account.id, false).into_iter().find(|d| d.device.id == added.id);
        let view = view.ok_or_else(|| Problem::internal(&"a device that was just added isn't listed"))?;
        Ok(device(view, &[], false).into())
    }

    async fn remove_p2p_device(&self, caller: Caller, device_id: String, query: RemoveP2pDeviceQuery) -> Outcome<()> {
        let service = self.p2p_service()?;
        let viewer = caller.viewer()?;
        let removed = service
            .remove_device(&device_id, viewer.account.id, viewer.is_admin(), query.added.unwrap_or(false))
            .await
            .map_err(failed)?;
        self.sign_out_removed(viewer.account.id, &removed).await?;
        Ok(().into())
    }

    async fn create_p2p_invite(&self, caller: Caller, body: P2pInviteRequest) -> Outcome<P2pInvite> {
        let service = self.p2p_service()?;
        let viewer = caller.viewer()?;
        // Off is said before anyone is asked for a password.
        service.require_running().map_err(failed)?;
        let target =
            self.pairing_target(&caller, body.user_id.as_deref(), body.password.as_ref(), body.two_factor_code).await?;
        service.pair_allowed(viewer.account.id).map_err(failed)?;
        let invite = service.make_invite(maker(&caller, target.id)?).await.map_err(failed)?;
        let info = service.info().ok_or_else(|| failed(p2p::Error::Off))?;
        let own: Vec<String> = info.settings.own().into_iter().map(|r| r.id).collect();
        let addrs = p2p::invite_addrs(&info.addrs, &own);
        let link = invite.link(&info.server_id, &self.server_name().await?, &addrs, &service.web_addrs());
        tracing::info!(target: "p2p", audit = true, by = viewer.account.id, "for" = target.id, "an invite was made");
        let expires = i32::try_from((invite.expires_at - now()).max(0)).unwrap_or(0);
        Ok(P2pInvite { link, expires_in_sec: expires, user: account(target), id_ending: service.id_ending() }.into())
    }

    async fn join_p2p(&self, caller: Caller, body: P2pJoinRequest) -> Outcome<P2pJoin> {
        let service = self.p2p_service()?;
        let viewer = caller.viewer()?;
        service.can_take_codes().map_err(failed)?;
        let target =
            self.pairing_target(&caller, body.user_id.as_deref(), body.password.as_ref(), body.two_factor_code).await?;
        service.pair_allowed(viewer.account.id).map_err(failed)?;
        let offer = service.offer_code(maker(&caller, target.id)?, &body.code).await.map_err(failed)?;
        tracing::info!(target: "p2p", audit = true, by = viewer.account.id, "for" = target.id, "a join code was typed in");
        let expires = i32::try_from(offer.expires_in_secs).unwrap_or(0);
        Ok(P2pJoin { expires_in_sec: expires, user: account(target) }.into())
    }

    async fn get_p2p_settings(&self, _: Caller) -> Outcome<P2pSettingsView> {
        let service = self.p2p_service()?;
        Ok(self.settings_view(service, None).await?.into())
    }

    async fn update_p2p_settings(&self, caller: Caller, body: P2pSettingsChange) -> Outcome<P2pSettingsView> {
        let service = self.p2p_service()?;
        let change = p2p::SettingsChange {
            enabled: body.enabled,
            port: body.port.map(unsigned).transpose()?,
            layers: body.layers.map(layers_of),
            devices_only: body.devices_only,
            relay_kbps: body.relay_kbps.map(unsigned).transpose()?,
            invite_files: body.invite_files,
            invite_asks: body.invite_asks,
            relay_on: body.relay_on,
            static_relays: body.static_relays,
            public_relay: body.public_relay,
            share_kbps: body.share_kbps.map(unsigned).transpose()?,
            share_max_height: body.share_max_height.map(unsigned).transpose()?,
            accept: body.accept.unwrap_or(false),
        };
        let changed = service.change_settings(change, &self.server_name().await?).await.map_err(failed)?;
        tracing::info!(target: "p2p", audit = true, by = caller.viewer()?.account.id, "the private connection settings were changed");
        let mut view = self.settings_view(service, changed.error).await?;
        view.settings = settings(changed.settings);
        Ok(view.into())
    }

    async fn get_p2p_status(&self, _: Caller) -> Outcome<P2pStatus> {
        let service = self.p2p_service()?;
        let status = service.status().await.map_err(failed)?;
        let c = status.counters;
        let counters = P2pCounters {
            streams_direct: count(c.streams_direct),
            streams_relayed: count(c.streams_relayed),
            refused_not_listed: count(c.refused_not_listed),
            refused_too_many: count(c.refused_too_many),
            enrols: count(c.enrols),
            enrols_refused: count(c.enrols_refused),
            path_changes: count(c.path_changes),
            relayed_bytes_sent: count(c.relayed_bytes_sent),
            registrations: count(c.registrations),
            registrations_failed: count(c.registrations_failed),
        };
        let s = &status.state;
        let node = status.running.then(|| P2pNode {
            reachability: s.reachability.clone(),
            nat_udp: s.nat_udp.clone(),
            nat_tcp: s.nat_tcp.clone(),
            dht_peers: i32::try_from(s.dht_peers).unwrap_or(i32::MAX),
            relays: i32::try_from(s.relays.len()).unwrap_or(i32::MAX),
            connected: i32::try_from(s.devices.len()).unwrap_or(i32::MAX),
            started_at: (s.started > 0).then(|| when(s.started)),
        });
        Ok(P2pStatus {
            running: status.running,
            server_id: Some(status.server_id).filter(|id| !id.is_empty()),
            addrs: status.addrs,
            error: Some(status.error).filter(|e| !e.is_empty()),
            node,
            counters,
            steps: status.checks.into_iter().map(check).collect(),
            verdict: status.verdict.map(verdict),
        }
        .into())
    }

    async fn check_p2p(&self, _: Caller) -> Outcome<P2pCheckResult> {
        let service = self.p2p_service()?;
        let status = service.status().await.map_err(failed)?;
        Ok(P2pCheckResult {
            checks: status.checks.into_iter().map(check).collect(),
            at: when(now()),
            verdict: status.verdict.map(verdict),
        }
        .into())
    }

    async fn test_p2p(&self, _: Caller) -> Outcome<P2pTestResult> {
        let service = self.p2p_service()?;
        let steps = service.connection_test().await.map_err(failed)?;
        let failed_steps = steps.iter().filter(|s| s.state == "fail").count();
        let steps = steps
            .into_iter()
            .map(|s| {
                let state = match s.state.as_str() {
                    "ok" => P2pTestState::Ok,
                    "warn" => P2pTestState::Warn,
                    _ => P2pTestState::Fail,
                };
                P2pTestStep { name: s.name, state, detail: s.detail }
            })
            .collect();
        // The same word on how things stand as the status shows, read now that the test has been through.
        let verdict = service.status().await.map_err(failed)?.verdict.map(verdict);
        Ok(P2pTestResult { steps, failed: i32::try_from(failed_steps).unwrap_or(i32::MAX), verdict }.into())
    }

    async fn rotate_p2p(&self, caller: Caller, body: Confirmation) -> Outcome<P2pSettingsView> {
        let service = self.p2p_service()?;
        let viewer = caller.viewer()?;
        let confirmed = self.core.confirm(viewer, text(body.password), body.code, caller.origin.address).await;
        confirmed.map_err(problem)?;
        let error = match service.rotate(&self.server_name().await?).await {
            Ok(failed_to_start) => failed_to_start,
            Err(e) => return Err(failed(e)),
        };
        tracing::warn!(target: "p2p", audit = true, by = viewer.account.id, "the server's connection key was replaced");
        Ok(self.settings_view(service, error).await?.into())
    }

    async fn list_p2p_relays(&self, _: Caller) -> Outcome<P2pRelayList> {
        let service = self.p2p_service()?;
        let relays = service.relays().await.map_err(failed)?.into_iter().map(own_relay).collect();
        let public = service.public_relays().await.map_err(failed)?.into_iter().map(public_relay).collect();
        Ok(P2pRelayList { relays, public }.into())
    }

    async fn prefer_p2p_relay(&self, caller: Caller, relay_id: String) -> Outcome<()> {
        let service = self.p2p_service()?;
        service.prefer_relay(&relay_id, &self.server_name().await?).await.map_err(failed)?;
        tracing::info!(target: "p2p", audit = true, by = caller.viewer()?.account.id, relay = %relay_id, "a relay was put first");
        Ok(().into())
    }

    async fn add_p2p_relay(&self, caller: Caller, body: P2pRelayNew) -> Outcome<P2pOwnRelay> {
        let service = self.p2p_service()?;
        let name = self.server_name().await?;
        let added = service.add_relay(body.code.expose(), body.accept.unwrap_or(false), &name).await.map_err(failed)?;
        tracing::info!(target: "p2p", audit = true, by = caller.viewer()?.account.id, relay = %added.relay.id, "a relay was added");
        Ok(own_relay(added).into())
    }

    async fn remove_p2p_relay(&self, caller: Caller, relay_id: String) -> Outcome<()> {
        let service = self.p2p_service()?;
        service.remove_relay(&relay_id, &self.server_name().await?).await.map_err(failed)?;
        tracing::info!(target: "p2p", audit = true, by = caller.viewer()?.account.id, relay = %relay_id, "a relay was removed");
        Ok(().into())
    }

    async fn get_p2p_relay(&self, _: Caller) -> Outcome<P2pRelay> {
        let page = self.p2p_service()?.relay_page().await.map_err(failed)?;
        let few = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
        Ok(P2pRelay {
            on: page.on,
            reached: match page.reached {
                p2p::relay::Reached::Yes => P2pRelayReached::Yes,
                p2p::relay::Reached::No => P2pRelayReached::No,
                p2p::relay::Reached::NotKnown => P2pRelayReached::Untried,
                p2p::relay::Reached::Off => P2pRelayReached::Off,
            },
            circuits: count(page.used.circuits),
            bytes: count(page.used.bytes),
            bps: count(page.used.bps),
            servers: page
                .used
                .servers
                .into_iter()
                .map(|g| P2pRelayServer { id: g.id, name: g.name, circuits: count(g.circuits), bytes: count(g.bytes) })
                .collect(),
            codes: page
                .codes
                .into_iter()
                .map(|c| P2pRelayCode {
                    id: c.id,
                    name: c.name,
                    most: number32(c.most),
                    used: few(c.servers.len()),
                    made_at: when(c.made_at),
                })
                .collect(),
            happened: page
                .used
                .happened
                .into_iter()
                .map(|h| P2pRelayHappened {
                    at: when(h.at),
                    server: h.server,
                    name: h.name,
                    refused: Some(h.refused).filter(|r| !r.is_empty()),
                })
                .collect(),
        }
        .into())
    }

    async fn restart_p2p_relay(&self, caller: Caller) -> Outcome<()> {
        let service = self.p2p_service()?;
        service.require_running().map_err(failed)?;
        service.restart(&self.server_name().await?).await.map_err(failed)?;
        tracing::info!(target: "p2p", audit = true, by = caller.viewer()?.account.id, "the connection helper was started again");
        Ok(().into())
    }

    async fn create_p2p_relay_code(&self, caller: Caller, body: P2pRelayCodeNew) -> Outcome<P2pRelayCodeText> {
        let service = self.p2p_service()?;
        let servers = body.servers.map(unsigned).transpose()?.unwrap_or(1);
        let made = service.make_relay_code(&body.name, servers).await.map_err(failed)?;
        let code = service.relay_code(&made.id).await.map_err(failed)?;
        tracing::info!(target: "p2p", audit = true, by = caller.viewer()?.account.id, name = %made.name, "a relay code was made");
        Ok(P2pRelayCodeText { id: made.id, code }.into())
    }

    async fn get_p2p_relay_code(&self, caller: Caller, code_id: String) -> Outcome<P2pRelayCodeText> {
        let code = self.p2p_service()?.relay_code(&code_id).await.map_err(failed)?;
        tracing::info!(target: "p2p", audit = true, by = caller.viewer()?.account.id, "a relay code was shown again");
        Ok(P2pRelayCodeText { id: code_id, code }.into())
    }

    async fn create_p2p_relay_code_file(&self, caller: Caller, code_id: String) -> Outcome<P2pRelayFile> {
        let viewer = caller.viewer()?;
        let from = viewer.account.display_name.clone().unwrap_or_else(|| viewer.account.name.clone());
        let made = self.p2p_service()?.relay_file(&code_id, &from).await.map_err(failed)?;
        tracing::info!(target: "p2p", audit = true, by = viewer.account.id, "a relay code was put in a file");
        Ok(P2pRelayFile {
            file_name: file_name(&format!("{} relay", self.server_name().await?)),
            file: STANDARD.encode(made.bytes).into(),
            file_password: made.password.unwrap_or_default().into(),
        }
        .into())
    }

    async fn open_p2p_relay_file(&self, _: Caller, body: P2pRelayFileOpen) -> Outcome<P2pRelayFileContents> {
        let not_one = || {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
                .detail("That isn't a .wittyrelay file.")
                .field("/file")
        };
        let bytes = STANDARD.decode(body.file.expose()).map_err(|_| not_one())?;
        let password = body.file_password.map(text).unwrap_or_default();
        let (code, server, from) = self.p2p_service()?.open_relay_file(bytes, password).await.map_err(failed)?;
        Ok(P2pRelayFileContents { code: code.into(), server, from }.into())
    }

    async fn take_back_p2p_relay_code(&self, caller: Caller, code_id: String) -> Outcome<()> {
        self.p2p_service()?.take_back_relay_code(&code_id).await.map_err(failed)?;
        tracing::info!(target: "p2p", audit = true, by = caller.viewer()?.account.id, "a relay code was taken back");
        Ok(().into())
    }

    async fn list_p2p_attempts(&self, _: Caller, query: ListP2pAttemptsQuery) -> Outcome<P2pAttemptList> {
        let service = self.p2p_service()?;
        let attempts = service
            .attempts(query.device.as_deref().unwrap_or(""))
            .into_iter()
            .map(|a| {
                let kind = match a.kind.as_str() {
                    "invite" => P2pAttemptKind::Invite,
                    "code" => P2pAttemptKind::Code,
                    _ => P2pAttemptKind::Connect,
                };
                let listed_as = service.device(&a.device);
                let listed = listed_as.is_some();
                // A listed device is called what the list calls it.
                let name =
                    listed_as.map(|d| d.name).filter(|n| !n.is_empty()).or(Some(a.name).filter(|n| !n.is_empty()));
                P2pAttempt {
                    at: when(a.at),
                    short: p2p::identity::short(&a.device).to_owned(),
                    listed,
                    kind,
                    ok: a.ok,
                    title: (!a.step.is_empty()).then(|| p2p::history::step_title(&a.step).to_owned()),
                    step: Some(a.step).filter(|s| !s.is_empty()),
                    name,
                    code: Some(a.code).filter(|c| !c.is_empty()),
                    reason: Some(a.reason).filter(|r| !r.is_empty()),
                    path: Some(a.path).filter(|p| !p.is_empty()),
                    count: i32::try_from(a.count).unwrap_or(i32::MAX),
                    device: a.device,
                }
            })
            .collect();
        let steps = p2p::history::STEPS
            .iter()
            .map(|(id, title)| P2pStep { id: (*id).into(), title: (*title).into() })
            .collect();
        Ok(P2pAttemptList { attempts, steps }.into())
    }
}
