// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Every way a device gets on the list goes through one table: a link (and its QR code), a code the device showed, or a
//! `.wittyrelay` file. Each lets in so many devices until a time, may ask first, and can be taken back.

use std::{
    sync::{Arc, PoisonError, atomic::Ordering},
    time::Duration,
};

use wittyrelay_file::{Contents, Invitation as InFile, Kind, SHORTEST, Server as FromServer};
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{
    Error, codes,
    control::{Attempt, EnrolAnswer, EnrolEvent},
    identity,
    invites::{self, Invite},
    now,
    service::{Offer, Service, lock},
    settings::Settings,
    store::{self, Device},
};

/// How many may be open at once.
pub const MAX_OPEN: usize = 64;
/// The longest a file works, in hours.
pub const MAX_HOURS: u32 = 720;
/// The most devices a file lets in.
pub const MAX_USES: u32 = 20;
/// How many devices may wait for a yes on one invitation.
const MAX_WAITING: i64 = 3;
/// A device that waits is forgotten after this, in seconds.
const WAITS: i64 = 24 * 3600;
/// How long one that was used or ran out stays in the list, in seconds.
const KEPT: i64 = 30 * 24 * 3600;
/// How long a device that waits is held on the line for the answer, before it asks again.
const HOLD: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 15 });
/// How many wrong numbers end a device's wait.
const MAX_WRONG: i64 = 3;
/// How hard a person's own file password has to be to guess: as a power of ten.
const GUESSES: f64 = 12.0;

/// How long an invitation handed to a TV works, in seconds.
const TV_LIFE: i64 = 300;

/// How an invitation is handed over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// A link, or its QR code.
    Link,
    /// A code the device showed.
    Code,
    /// A `.wittyrelay` file.
    File,
    /// Handed to a TV by a phone beside it.
    Tv,
}

impl Way {
    fn text(self) -> &'static str {
        match self {
            Way::Link => "link",
            Way::Code => "code",
            Way::File => "file",
            Way::Tv => "tv",
        }
    }

    fn of(text: &str) -> Way {
        match text {
            "file" => Way::File,
            "tv" => Way::Tv,
            "code" => Way::Code,
            _ => Way::Link,
        }
    }
}

/// Who makes an invitation, and for whom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Maker {
    /// The account that makes it.
    pub by: i64,
    /// Its sign-in.
    pub session: i64,
    /// The listed device it is made on, or nothing.
    pub device: String,
    /// The account a device will be signed in as.
    pub account: i64,
}

/// How a file is locked.
#[derive(Clone, PartialEq, Eq)]
pub enum Lock {
    /// With words made here.
    Made,
    /// With a password of theirs.
    Own(String),
    /// Not at all.
    None,
}

/// What a file should be.
#[derive(Clone)]
pub struct FileWish {
    /// Who makes it, and for whom.
    pub maker: Maker,
    /// The name of the profile a device will be signed in as.
    pub profile: String,
    /// That profile is an administrator's.
    pub administrator: bool,
    /// What the maker is called in it.
    pub from: String,
    /// The server's colour, `#rrggbb`, or nothing.
    pub color: String,
    /// What it is called in the list.
    pub name: String,
    /// How long it works.
    pub hours: u32,
    /// How many devices it lets in.
    pub uses: u32,
    /// Each device waits for a yes.
    pub asks: bool,
    /// How it is locked.
    pub lock: Lock,
    /// It goes straight to a TV over an encrypted connection: open, once, for five minutes, and nothing above about
    /// time, uses, asking and locks counts.
    pub tv: bool,
}

/// A file that was made. It and its password are kept nowhere.
#[derive(Clone)]
pub struct MadeFile {
    /// The invitation's ID.
    pub id: String,
    /// The file.
    pub bytes: Vec<u8>,
    /// The words made for it.
    pub password: Option<String>,
    /// When it runs out, in Unix seconds.
    pub until: i64,
}

/// A device that came with an invitation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrival {
    /// Its ID.
    pub device: String,
    /// What it calls itself.
    pub name: String,
    /// `android`, `desktop` and so on.
    pub platform: String,
    /// When it came.
    pub at: i64,
}

/// An invitation as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// Its ID.
    pub id: String,
    /// How it was handed over.
    pub way: Way,
    /// What its maker called it.
    pub name: String,
    /// The account that made it.
    pub made_by: i64,
    /// The account devices are signed in as.
    pub account_id: i64,
    /// When it was made.
    pub made_at: i64,
    /// When it runs out.
    pub expires_at: i64,
    /// How many devices it lets in.
    pub uses: u32,
    /// Each device waits for a yes.
    pub asks: bool,
    /// How many more showed it when it was used up.
    pub others: u32,
    /// Who came in with it.
    pub devices: Vec<Arrival>,
    /// Who waits.
    pub waiting: Vec<Arrival>,
}

/// What administrators, and whoever made an invitation, are told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct News {
    /// The account that made the invitation.
    pub made_by: i64,
    /// The account it is for.
    pub account: i64,
    /// What the device calls itself.
    pub device: String,
    /// What sort of device it says it is: `android`, `apple`, `desktop` and so on.
    pub platform: String,
    /// The address it came from, or empty.
    pub from: String,
    /// Whether it came through a relay, so that `from` isn't its own address.
    pub relayed: bool,
    /// What happened.
    pub what: What,
}

/// See [`News`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// It waits for a yes.
    Waits,
    /// It came in.
    CameIn,
    /// It showed an invitation that somebody else had used up.
    AlsoHadIt,
}

/// Tells the people it concerns.
pub type Tells = Arc<dyn Fn(News) + Send + Sync>;

struct Row {
    hash: String,
    made_by: i64,
    from_device: String,
    account_id: i64,
    expires_at: i64,
    uses: i64,
    asks: bool,
}

fn row(c: &Connection, hash: &str) -> Result<Option<Row>, Error> {
    let sql = "SELECT hash, made_by, from_device, account_id, expires_at, uses, asks FROM p2p_invites WHERE hash = ?1";
    let found = c.query_row(sql, [hash], |r| {
        Ok(Row {
            hash: r.get(0)?,
            made_by: r.get(1)?,
            from_device: r.get(2)?,
            account_id: r.get(3)?,
            expires_at: r.get(4)?,
            uses: r.get(5)?,
            asks: r.get(6)?,
        })
    });
    Ok(found.optional()?)
}

/// Those that still let somebody in.
const OPEN: &str = "expires_at >= ?1 AND uses > (SELECT count(*) FROM p2p_arrivals a WHERE a.invite = p2p_invites.hash \
                    AND a.state = 'in')";

/// The enrol keys the owner's relays let through.
pub(crate) fn enrol_ids(c: &Connection, now: i64) -> Result<Vec<String>, Error> {
    let mut statement = c.prepare(&format!("SELECT enrol_id FROM p2p_invites WHERE {OPEN}"))?;
    Ok(statement.query_map([now], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

/// Forgets what is over: long ago for one that was used, soon for one that wasn't.
fn purge(c: &Connection, now: i64) -> Result<(), Error> {
    c.execute(
        "DELETE FROM p2p_arrivals WHERE state = 'waiting' AND (at < ?1 OR invite IN (SELECT hash FROM p2p_invites WHERE expires_at < ?2))",
        params![now - WAITS, now],
    )?;
    c.execute(
        "DELETE FROM p2p_invites WHERE expires_at < ?1 OR (expires_at < ?2 AND way <> 'file' AND NOT EXISTS \
         (SELECT 1 FROM p2p_arrivals a WHERE a.invite = p2p_invites.hash AND a.state = 'in'))",
        params![now - KEPT, now - 3600],
    )?;
    Ok(())
}

/// What showing an invitation came to.
enum Outcome {
    /// It is on the list. `again`: it showed it before.
    In {
        device: Box<Device>,
        again: bool,
        by: i64,
    },
    /// Somebody has to say yes. `new`: they don't know yet.
    Waits {
        number: String,
        new: bool,
        by: i64,
        account: i64,
    },
    /// It was used up by somebody else.
    AlsoHadIt {
        by: i64,
        account: i64,
    },
    No(&'static str, String),
}

fn no(reason: &'static str, words: &str) -> Outcome {
    Outcome::No(reason, words.to_owned())
}

const USED: &str = "That invitation has already been used. Ask for a new one.";
const TURNED_AWAY: &str = "The answer was no. Ask whoever sent you the invitation.";

/// A device that proved its key shows an invitation.
struct Shown<'a> {
    hash: &'a str,
    device: &'a str,
    name: &'a str,
    platform: &'a str,
    /// The code it came with, which works once.
    join: Option<&'a str>,
    /// A new one's number, should it have to wait.
    number: &'a str,
}

fn arrive(tx: &Connection, shown: &Shown<'_>, at: i64) -> Result<Outcome, Error> {
    let Some(invite) = row(tx, shown.hash)? else {
        return Ok(no("wrong", "That invitation isn't right, or was taken back. Ask for a new one."));
    };
    let mine: Option<(String, String, i64, i64)> = tx
        .query_row(
            "SELECT state, number, at, reshows FROM p2p_arrivals WHERE invite = ?1 AND device = ?2",
            params![invite.hash, shown.device],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let (state, number, came, reshows) = mine.unwrap_or_default();
    // Its first answer may have been lost: for a while it is answered again.
    let again = state == "in";
    if again && (at - came > invites::TTL || reshows >= invites::MAX_RESHOWS) {
        return Ok(no("used", USED));
    }
    if state == "no" {
        return Ok(no("refused", TURNED_AWAY));
    }
    if !again && at > invite.expires_at {
        return Ok(no("expired", "That invitation has run out. Ask for a new one."));
    }
    if !still_for_them(tx, invite.made_by, invite.account_id)? {
        return Ok(no("expired", "That invitation is no longer good for that profile. Ask for a new one."));
    }
    let (by, account) = (invite.made_by, invite.account_id);
    let waiting = |tx: &Connection| {
        let sql = "SELECT count(*) FROM p2p_arrivals WHERE invite = ?1 AND state = 'waiting'";
        tx.query_row(sql, [&invite.hash], |r| r.get::<_, i64>(0))
    };
    if state.is_empty() {
        let sql = "SELECT count(*) FROM p2p_arrivals WHERE invite = ?1 AND state IN ('in', 'yes')";
        if tx.query_row(sql, [&invite.hash], |r| r.get::<_, i64>(0))? >= invite.uses {
            tx.execute("UPDATE p2p_invites SET others = others + 1 WHERE hash = ?1", [&invite.hash])?;
            return Ok(Outcome::AlsoHadIt { by, account });
        }
    }
    let removed: bool =
        tx.query_row("SELECT EXISTS (SELECT 1 FROM p2p_removed WHERE id = ?1)", [shown.device], |r| r.get(0))?;
    if removed && !is_admin(tx, by)? {
        return Ok(no(
            "refused",
            "An administrator took this device off the list. Only an administrator can let it back in.",
        ));
    }
    // Everything that could still refuse the device is asked before anyone is, or the invitation is used.
    if let Err(refusal) = store::can_add(tx, account, shown.device)? {
        return Ok(Outcome::No("refused", refusal.error().to_string()));
    }
    if invite.asks && state.is_empty() {
        if waiting(tx)? >= MAX_WAITING {
            return Ok(no("refused", "Several devices already wait with this invitation. Ask for a new one."));
        }
        tx.execute(
            "INSERT INTO p2p_arrivals (invite, device, name, platform, at, state, number) VALUES (?1, ?2, ?3, ?4, ?5, 'waiting', ?6)",
            params![invite.hash, shown.device, shown.name, shown.platform, at, shown.number],
        )?;
        return Ok(Outcome::Waits { number: shown.number.to_owned(), new: true, by, account });
    }
    if state == "waiting" {
        return Ok(Outcome::Waits { number, new: false, by, account });
    }
    let from = &invite.from_device;
    let device = match store::add_device(tx, account, shown.device, shown.name, shown.platform, "invite", from, at)? {
        Ok(device) => device,
        Err(refusal) => return Ok(Outcome::No("refused", refusal.error().to_string())),
    };
    if again {
        let sql = "UPDATE p2p_arrivals SET reshows = reshows + 1 WHERE invite = ?1 AND device = ?2";
        tx.execute(sql, params![invite.hash, shown.device])?;
    } else {
        tx.execute("DELETE FROM p2p_removed WHERE id = ?1", [shown.device])?;
        tx.execute(
            "INSERT INTO p2p_arrivals (invite, device, name, platform, at, state, number) VALUES (?1, ?2, ?3, ?4, ?5, 'in', '') \
             ON CONFLICT DO UPDATE SET at = excluded.at, state = 'in', number = ''",
            params![invite.hash, shown.device, shown.name, shown.platform, at],
        )?;
    }
    if let Some(find) = shown.join {
        tx.execute("DELETE FROM p2p_joins WHERE find = ?1", [find])?;
    }
    Ok(Outcome::In { device: Box::new(device), again, by })
}

fn is_admin(c: &Connection, account: i64) -> Result<bool, Error> {
    let sql = "SELECT EXISTS (SELECT 1 FROM accounts WHERE id = ?1 AND role = 'admin')";
    Ok(c.query_row(sql, [account], |r| r.get(0))?)
}

/// Whether whoever made an invitation may still sign a device in as the profile it is for: an adult, or an
/// administrator, for themselves or for a kids' or guest profile.
fn still_for_them(c: &Connection, by: i64, account: i64) -> Result<bool, Error> {
    let roles: Option<(String, String)> = c
        .query_row(
            "SELECT m.role, t.role FROM accounts m, accounts t WHERE m.id = ?1 AND t.id = ?2",
            params![by, account],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(roles.is_some_and(|(maker, target)| {
        matches!(maker.as_str(), "admin" | "adult") && (by == account || matches!(target.as_str(), "kids" | "guest"))
    }))
}

/// Six digits.
fn digits() -> Result<String, Error> {
    let mut b = [0_u8; 8];
    getrandom::fill(&mut b).map_err(|e| Error::Crypto(e.to_string()))?;
    Ok(format!("{:06}", u64::from_le_bytes(b) % 1_000_000))
}

/// Whether a person's own password is good enough for a file.
fn check_own(password: &str, about: &[&str]) -> Result<(), Error> {
    let bad = |words: &str| Err(Error::invalid("/filePassword", words));
    let Ok(clean) = wittyrelay_file::normal(password) else {
        return bad("Some of these characters can't be typed on every device. Choose others.");
    };
    if clean.chars().count() < SHORTEST {
        return bad("Use at least 12 characters, or let the server make one.");
    }
    if zxcvbn::zxcvbn(&clean, about).guesses_log10() < GUESSES {
        return bad("This one is easy to guess. Use words that don't belong together, or let the server make one.");
    }
    Ok(())
}

impl Service {
    /// Who is told when a device waits, comes in, or shows an invitation somebody else used. Set once.
    pub fn tells_with(&self, tells: Tells) {
        let _ = self.inner.tells.set(tells);
    }

    fn tell_people(&self, news: News) {
        if let Some(tells) = self.inner.tells.get() {
            tells(news);
        }
    }

    // ---------------------------------------------------------------- making them

    /// Makes a link that puts one device on the list, for fifteen minutes. It ends when the sign-in that made it does.
    pub async fn make_invite(&self, maker: Maker) -> Result<Invite, Error> {
        self.require_running()?;
        let made = self.keep(maker, Way::Link, String::new(), invites::TTL, 1, false, None).await?;
        self.refresh().await;
        Ok(made.0)
    }

    /// Takes a code typed in by someone signed in: the server makes itself findable by whoever shows it, and puts that
    /// device on the list once, as it does for a link. The code is never kept, only the two keys made from it.
    pub async fn offer_code(&self, maker: Maker, typed: &str) -> Result<Offer, Error> {
        let clean = codes::clean(typed).ok_or_else(|| Error::invalid("/code", codes::NOT_A_CODE))?;
        self.can_take_codes()?;
        // Argon2id costs 32 MiB and some tens of milliseconds, so it doesn't run on the executor.
        let keys = tokio::task::spawn_blocking(move || codes::keys(&clean, codes::hour(now())))
            .await
            .map_err(|_| Error::Crypto("the code couldn't be worked on".into()))?
            .ok_or_else(|| Error::Crypto("the code couldn't be worked on".into()))?;
        self.keep(maker, Way::Code, String::new(), invites::TTL, 1, false, Some(keys)).await?;
        self.refresh().await;
        Ok(Offer { expires_in_secs: codes::TTL })
    }

    /// Makes a `.wittyrelay` file.
    pub async fn make_file(&self, wish: FileWish) -> Result<MadeFile, Error> {
        self.require_running()?;
        let settings = self.settings().await?;
        if !settings.invite_files && !wish.tv {
            return Err(Error::Conflict("An administrator turned .wittyrelay files off on this server.".into()));
        }
        if !(1..=MAX_HOURS).contains(&wish.hours) {
            return Err(Error::invalid("/hours", "A file works for 1 hour to 30 days."));
        }
        let uses = if wish.administrator || wish.tv { 1 } else { wish.uses };
        if !(1..=MAX_USES).contains(&uses) {
            return Err(Error::invalid("/uses", "A file lets in 1 to 20 devices."));
        }
        // Whoever holds the phone just compared the pictures and pressed OK on the TV.
        let asks = settings.invite_asks || (!wish.tv && (wish.asks || wish.administrator));
        // Who has a file can guess at its password for as long as the file works, and nobody notices.
        let needs_words = wish.administrator || wish.hours > 24 || uses > 1 || !asks;
        let server_name = lock(&self.inner.name).clone();
        let password = match &wish.lock {
            _ if wish.tv => None,
            Lock::Made => Some(wittyrelay_file::made_words().map_err(|e| Error::Crypto(e.to_string()))?),
            _ if needs_words => {
                return Err(Error::invalid(
                    "/lock",
                    "A file that lasts longer than a day, lets in several devices, doesn't ask first or is for an administrator is locked with words the server makes.",
                ));
            }
            Lock::Own(own) => {
                check_own(own, &[&server_name, &wish.profile, &wish.from, &wish.name])?;
                Some(own.clone())
            }
            Lock::None => None,
        };
        let name = store::clean_name(&wish.name, 80);
        let (way, life) = if wish.tv { (Way::Tv, TV_LIFE) } else { (Way::File, i64::from(wish.hours) * 3600) };
        let (invite, id) = self.keep(wish.maker, way, name, life, uses, asks, None).await?;
        let own: Vec<String> = settings.own().into_iter().map(|r| r.id).collect();
        let contents = Contents {
            kind: Kind::Invite,
            server: FromServer {
                id: self.server_id().await?.ok_or(Error::Off)?,
                name: store::clean_name(&server_name, 80),
                color: wish.color,
                picture: String::new(),
            },
            addrs: [self.addrs(), self.web_addrs()].iter().flat_map(|a| invites::invite_addrs(a, &own)).collect(),
            invite: Some(InFile {
                secret: invite.secret,
                until: invite.expires_at,
                uses,
                asks,
                profile: store::clean_name(&wish.profile, 80),
                administrator: wish.administrator,
            }),
            relay: None,
            from: store::clean_name(&wish.from, 80),
            made: now(),
            protected: false,
            must: Vec::new(),
        };
        let bytes = self.write_file(contents, password.clone()).await?;
        self.refresh().await;
        let password = password.filter(|_| wish.lock == Lock::Made);
        Ok(MadeFile { id, bytes, password, until: invite.expires_at })
    }

    /// A relay code as a file, locked with words made here: it works until it is taken back.
    pub async fn relay_file(&self, code_id: &str, from: &str) -> Result<MadeFile, Error> {
        let code = self.relay_code(code_id).await?;
        let contents = Contents {
            kind: Kind::Relay,
            server: FromServer {
                id: self.server_id().await?.ok_or(Error::Off)?,
                name: store::clean_name(&lock(&self.inner.name).clone(), 80),
                color: String::new(),
                picture: String::new(),
            },
            addrs: Vec::new(),
            invite: None,
            relay: Some(code),
            from: store::clean_name(from, 80),
            made: now(),
            protected: false,
            must: Vec::new(),
        };
        let words = wittyrelay_file::made_words().map_err(|e| Error::Crypto(e.to_string()))?;
        let bytes = self.write_file(contents, Some(words.clone())).await?;
        Ok(MadeFile { id: code_id.to_owned(), bytes, password: Some(words), until: 0 })
    }

    async fn write_file(&self, contents: Contents, password: Option<String>) -> Result<Vec<u8>, Error> {
        let seed = self.seed().await?;
        // Locking takes 64 MiB and a moment.
        tokio::task::spawn_blocking(move || contents.write(password.as_deref(), |text| seed.sign(text)))
            .await
            .map_err(|_| Error::Crypto("the file couldn't be made".into()))?
            .map_err(|e| Error::Crypto(e.to_string()))
    }

    /// What a file for a relay holds: the code, the name of the server it is from, and who made it. Nothing is
    /// contacted.
    pub async fn open_relay_file(&self, bytes: Vec<u8>, password: String) -> Result<(String, String, String), Error> {
        use wittyrelay_file::{Bad, Opened};
        let _one_at_a_time = self.inner.unlocking.lock().await;
        let read = tokio::task::spawn_blocking(move || match wittyrelay_file::open(&bytes)? {
            Opened::Open(contents) => Ok(Some(*contents)),
            Opened::Locked(_) if password.is_empty() => Ok(None),
            Opened::Locked(locked) => locked.unlock(&password).map(Some),
        });
        let read = read.await.map_err(|_| Error::Crypto("the file couldn't be read".into()))?;
        let contents = match read {
            Ok(Some(contents)) => contents,
            Ok(None) => return Err(Error::invalid("/filePassword", "This file is locked. Type its password.")),
            Err(bad @ Bad::Password) => return Err(Error::invalid("/filePassword", bad.to_string())),
            Err(bad) => return Err(Error::invalid("/file", bad.to_string())),
        };
        let Some(code) = contents.relay.filter(|_| contents.kind == Kind::Relay) else {
            let words = "This file invites a device, not a server. Open it in a WittyMediaServer app.";
            return Err(Error::invalid("/file", words));
        };
        Ok((code, contents.server.name, contents.from))
    }

    #[allow(clippy::too_many_arguments)]
    async fn keep(
        &self,
        maker: Maker,
        way: Way,
        name: String,
        life: i64,
        uses: u32,
        asks: bool,
        join: Option<codes::Keys>,
    ) -> Result<(Invite, String), Error> {
        let random = |e: getrandom::Error| Error::Crypto(e.to_string());
        let secret = invites::new_secret().map_err(random)?;
        let id = invites::token(12).map_err(random)?;
        let at = now();
        let invite =
            Invite { enrol_id: identity::enrol_id(&secret), expires_at: at + life, account_id: maker.account, secret };
        let (hash, enrol_id, until, given) =
            (invites::secret_hash(&invite.secret), invite.enrol_id.clone(), invite.expires_at, id.clone());
        self.inner
            .db
            .write(move |tx| {
                purge(tx, at)?;
                let busy = |words: &str| Error::Busy { words: words.into(), wait: Duration::from_secs(60) };
                let open: i64 =
                    tx.query_row(&format!("SELECT count(*) FROM p2p_invites WHERE {OPEN}"), [at], |r| r.get(0))?;
                let theirs: i64 = tx.query_row(
                    &format!("SELECT count(*) FROM p2p_invites WHERE {OPEN} AND made_by = ?2"),
                    [at, maker.by],
                    |r| r.get(0),
                )?;
                if open as usize >= MAX_OPEN || theirs as usize >= invites::MAX_OPEN {
                    return Err(busy("Too many invitations are open. Take back some that aren't needed any more."));
                }
                if join.is_some() && store::joins_live(tx, at)?.len() >= codes::MAX_WAITING {
                    return Err(busy("Too many devices are waiting to join. Try again in a few minutes."));
                }
                // The device it is made on, also when that is at home just now and came without the helper.
                let used_on: Option<String> = tx
                    .query_row("SELECT p2p_devices FROM sessions WHERE id = ?1", [maker.session], |r| r.get(0))
                    .optional()?;
                let used_on = used_on.unwrap_or_default();
                let from_device = Some(maker.device.as_str())
                    .filter(|d| !d.is_empty())
                    .or_else(|| used_on.rsplit(',').next())
                    .unwrap_or_default();
                let session = (way != Way::File).then_some(maker.session);
                tx.execute(
                    "INSERT INTO p2p_invites (hash, id, way, name, made_by, session_id, from_device, account_id, enrol_id, \
                     made_at, expires_at, uses, asks) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                    params![
                        hash, given, way.text(), name, maker.by, session, from_device, maker.account, enrol_id, at,
                        until, uses, asks
                    ],
                )?;
                if let Some(k) = join {
                    let row = store::JoinRow { find: k.find, proof: k.proof, invite: hash, expires_at: until, wrong: 0 };
                    store::join_insert(tx, &row)?;
                }
                Ok(())
            })
            .await?;
        Ok((invite, id))
    }

    // ---------------------------------------------------------------- the list

    /// The invitations that are kept: an account's own, or everyone's for an administrator.
    pub async fn invitations(&self, by: i64, admin: bool) -> Result<Vec<Listed>, Error> {
        let at = now();
        self.inner
            .db
            .write(move |tx| {
                purge(tx, at)?;
                let mut statement = tx.prepare(
                    "SELECT hash, id, way, name, made_by, account_id, made_at, expires_at, uses, asks, others \
                     FROM p2p_invites WHERE made_by = ?1 OR ?2 ORDER BY made_at DESC, id",
                )?;
                let rows = statement.query_map(params![by, admin], |r| {
                    let listed = Listed {
                        id: r.get(1)?,
                        way: Way::of(&r.get::<_, String>(2)?),
                        name: r.get(3)?,
                        made_by: r.get(4)?,
                        account_id: r.get(5)?,
                        made_at: r.get(6)?,
                        expires_at: r.get(7)?,
                        uses: r.get(8)?,
                        asks: r.get(9)?,
                        others: r.get(10)?,
                        devices: Vec::new(),
                        waiting: Vec::new(),
                    };
                    Ok((r.get::<_, String>(0)?, listed))
                })?;
                let mut out = Vec::new();
                let mut came = tx.prepare(
                    "SELECT device, name, platform, at, state FROM p2p_arrivals WHERE invite = ?1 ORDER BY at",
                )?;
                for found in rows {
                    let (hash, mut listed) = found?;
                    let arrivals = came.query_map([&hash], |r| {
                        let (device, name, platform, at) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
                        Ok((Arrival { device, name, platform, at }, r.get::<_, String>(4)?))
                    })?;
                    for arrival in arrivals {
                        let (arrival, state) = arrival?;
                        match state.as_str() {
                            "in" | "yes" => listed.devices.push(arrival),
                            "waiting" => listed.waiting.push(arrival),
                            _ => {}
                        }
                    }
                    out.push(listed);
                }
                Ok(out)
            })
            .await
    }

    /// Answers a device that waits: yes, with the number it shows, or no. An administrator does, or whoever made the
    /// invitation unless administrators are asked for all.
    pub async fn answer_invitation(
        &self,
        id: &str,
        device: &str,
        number: Option<&str>,
        by: i64,
        admin: bool,
    ) -> Result<(), Error> {
        let (id, device) = (id.to_owned(), device.to_owned());
        let number = number.map(|n| n.chars().filter(char::is_ascii_digit).collect::<String>());
        let only_admins = self.settings().await?.invite_asks;
        let wrong = self
            .inner
            .db
            .write(move |tx| {
                let sql = "SELECT i.hash, i.made_by, a.number, a.wrong FROM p2p_invites i JOIN p2p_arrivals a ON a.invite = i.hash \
                           WHERE i.id = ?1 AND a.device = ?2 AND a.state = 'waiting'";
                let found: Option<(String, i64, String, i64)> = tx
                    .query_row(sql, params![id, device], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                    .optional()?;
                let (hash, _, shown, wrong) = found
                    .filter(|(_, made_by, ..)| admin || (*made_by == by && !only_admins))
                    .ok_or(Error::NotFound)?;
                let right = number.as_ref() == Some(&shown);
                let state = match number {
                    Some(_) if right => "yes",
                    Some(_) if wrong + 1 < MAX_WRONG => "waiting",
                    _ => "no",
                };
                tx.execute(
                    "UPDATE p2p_arrivals SET state = ?1, wrong = wrong + 1 WHERE invite = ?2 AND device = ?3",
                    params![state, hash, device],
                )?;
                Ok::<_, Error>(number.is_some() && !right)
            })
            .await?;
        self.inner.answered.notify_waiters();
        if wrong {
            return Err(Error::invalid(
                "/number",
                "That isn't the number on this device. Somebody else may be trying to get in: ask the person to read it to you.",
            ));
        }
        Ok(())
    }

    /// Takes an invitation back, with the devices it let in when `devices`. Gives those that were removed.
    pub async fn end_invitation(&self, id: &str, by: i64, admin: bool, devices: bool) -> Result<Vec<Device>, Error> {
        let id = id.to_owned();
        let came: Vec<String> = self
            .inner
            .db
            .write(move |tx| {
                let found: Option<String> = tx
                    .query_row(
                        "SELECT hash FROM p2p_invites WHERE id = ?1 AND (made_by = ?2 OR ?3)",
                        params![id, by, admin],
                        |r| r.get(0),
                    )
                    .optional()?;
                let hash = found.ok_or(Error::NotFound)?;
                let came = tx
                    .prepare("SELECT device FROM p2p_arrivals WHERE invite = ?1 AND state = 'in'")?
                    .query_map([&hash], |r| r.get(0))?
                    .collect::<Result<_, _>>()?;
                tx.execute("DELETE FROM p2p_invites WHERE hash = ?1", [&hash])?;
                Ok::<_, Error>(came)
            })
            .await?;
        let mut removed = Vec::new();
        for device in came.iter().filter(|_| devices) {
            match self.remove_device(device, by, admin, false).await {
                Ok(gone) => removed.extend(gone),
                Err(Error::NotFound) => {}
                Err(e) => return Err(e),
            }
        }
        self.inner.answered.notify_waiters();
        self.refresh().await;
        Ok(removed)
    }

    /// Takes back every invitation of an account that still lets somebody in, or everyone's.
    pub async fn end_invitations(&self, by: Option<i64>) -> Result<(), Error> {
        let at = now();
        self.inner
            .db
            .write(move |tx| {
                let sql = format!("DELETE FROM p2p_invites WHERE {OPEN} AND (?2 IS NULL OR made_by = ?2)");
                tx.execute(&sql, params![at, by])?;
                Ok::<_, Error>(())
            })
            .await?;
        self.inner.answered.notify_waiters();
        self.refresh().await;
        Ok(())
    }

    // ---------------------------------------------------------------- a device shows one

    /// Answers a device that shows an invitation or a code. One that waits for a yes is told its number at once; when it
    /// asks again it is held on the line for a moment, so that it hears of the answer soon.
    pub(crate) async fn shown(&self, e: EnrolEvent) {
        let (answer, held) = self.enrol(&e, true).await;
        if !held {
            return self.answer(answer).await;
        }
        let this = self.clone();
        tokio::spawn(async move {
            let _ = tokio::time::timeout(HOLD, this.inner.answered.notified()).await;
            let (answer, _) = this.enrol(&e, false).await;
            this.answer(answer).await;
        });
    }

    async fn answer(&self, answer: EnrolAnswer) {
        // The new list first: the helper tells the owner's relays about the device before it answers it (`relayReady`),
        // and it reads its input in order.
        if answer.ok {
            self.refresh().await;
        }
        let ok = answer.ok;
        self.tell(&crate::control::Command::Enrol(answer));
        if !ok {
            self.refresh().await;
        }
    }

    /// The flag says that the device waits and knows its number.
    async fn enrol(&self, e: &EnrolEvent, counted: bool) -> (EnrolAnswer, bool) {
        let (server_name, server_id, addrs) = {
            let rt = lock(&self.inner.run);
            (lock(&self.inner.name).clone(), rt.server_id.clone(), rt.addrs.clone())
        };
        let device_name = store::clean_name(&e.name, 60);
        let refuse = |reason: &str, words: &str, device: &str| {
            self.inner.enrols_refused.fetch_add(1, Ordering::Relaxed);
            tracing::info!(target: "p2p", device = identity::short(device), why = reason, from = %e.from, "an invitation was refused");
            self.note(Attempt {
                device: device.to_owned(),
                name: device_name.clone(),
                kind: e.kind.clone(),
                step: "sign-in".into(),
                code: reason.to_owned(),
                reason: words.to_owned(),
                ..Attempt::default()
            });
            (EnrolAnswer::no(e.reference, reason, words), false)
        };
        let Ok(shown_by) = identity::check_id(&e.id) else {
            return refuse("wrong", "That isn't a device's connection ID.", &e.id);
        };
        // Everyone with the same file has the same enrol key, so those are counted by the device they speak for: one
        // that keeps trying doesn't hold up the others.
        let tries_as = if e.device.is_empty() { &shown_by } else { &e.device };
        let allowed = !counted
            || ((e.from.is_empty() || self.inner.enrol_addr.allow(&e.from))
                && self.inner.enrol_peer.allow(tries_as)
                && self.inner.enrol_all.allow("all"));
        if !allowed {
            self.inner.enrols_refused.fetch_add(1, Ordering::Relaxed);
            let words = "Too many tries from this device. Wait a minute and try again.";
            return (EnrolAnswer::no(e.reference, "too-many-tries", words), false);
        }
        let at = now();
        // Which invitation does it stand for, and which key is its own?
        let (hash, enrol_key, join) = match e.kind.as_str() {
            "invite" if invites::SECRET_LEN.contains(&e.secret.len()) => {
                (invites::secret_hash(&e.secret), identity::enrol_id(&e.secret), None)
            }
            "code" => {
                let find = e.find.clone();
                let looked = self.inner.db.read(move |c| store::join_get(c, &find, at)).await;
                let Ok(Some(waiting)) = looked else {
                    return refuse("wrong", "No such code is waiting on this server.", &shown_by);
                };
                if !e.proved {
                    // A guess at the code. A few wrong ones and it gives up.
                    let find = waiting.find.clone();
                    let _ = self
                        .inner
                        .db
                        .write(move |tx| {
                            tx.execute("UPDATE p2p_joins SET wrong = wrong + 1 WHERE find = ?1", [&find])?;
                            tx.execute(
                                "DELETE FROM p2p_joins WHERE find = ?1 AND wrong >= ?2",
                                params![find, codes::MAX_WRONG],
                            )?;
                            Ok::<_, Error>(())
                        })
                        .await;
                    return refuse("wrong", "That code isn't right.", &shown_by);
                }
                let key = codes::unhex(&waiting.find).map(|f| identity::join_enrol_id(&f)).unwrap_or_default();
                (waiting.invite, key, Some(waiting.find))
            }
            _ => return refuse("wrong", "That invitation isn't right. Ask for a new one.", &shown_by),
        };
        let Ok(listed) = identity::listed_key(&e.device, &e.device_sig, &shown_by, &server_id, Some(&enrol_key)) else {
            return refuse(
                "wrong",
                "That invitation was shown on behalf of a device it couldn't speak for.",
                &shown_by,
            );
        };
        if listed == server_id {
            return refuse("refused", "That is this server's own ID.", &listed);
        }
        let failed = "The server couldn't use that invitation just now. Try again.";
        let Ok(number) = digits() else { return refuse("refused", failed, &listed) };
        let (device, name, platform) = (listed.clone(), device_name.clone(), store::clean_name(&e.platform, 24));
        let outcome = self
            .inner
            .db
            .write(move |tx| {
                let shown = Shown {
                    hash: &hash,
                    device: &device,
                    name: if name.is_empty() { "A device" } else { &name },
                    platform: &platform,
                    join: join.as_deref(),
                    number: &number,
                };
                arrive(tx, &shown, at)
            })
            .await;
        let platform_name = store::clean_name(&e.platform, 24);
        let news = |made_by, account, what| News {
            made_by,
            account,
            device: device_name.clone(),
            platform: platform_name.clone(),
            from: e.from.clone(),
            relayed: e.relayed,
            what,
        };
        match outcome {
            Ok(Outcome::In { device, again, by }) => {
                let account = device.account_id;
                let code = self.inner.sign_in.get().and_then(|make| make(account, by, &device.id)).unwrap_or_default();
                self.listed_now(&device);
                self.inner.enrols.fetch_add(1, Ordering::Relaxed);
                self.note(Attempt {
                    device: device.id.clone(),
                    name: device.name.clone(),
                    kind: e.kind.clone(),
                    ok: true,
                    ..Attempt::default()
                });
                if again {
                    tracing::info!(target: "p2p", device = identity::short(&device.id), "a device showed the invitation that let it in again");
                } else {
                    tracing::info!(
                        target: "p2p",
                        audit = true,
                        device = identity::short(&device.id),
                        name = %device.name,
                        platform = %device.platform,
                        through_relay = device.id != shown_by,
                        from = %e.from,
                        "a device was let in by an invitation"
                    );
                    self.tell_people(news(by, account, What::CameIn));
                }
                let reference = e.reference;
                (EnrolAnswer { reference, ok: true, code, server_name, addrs, ..EnrolAnswer::default() }, false)
            }
            Ok(Outcome::Waits { number, new, by, account }) => {
                if new {
                    tracing::info!(target: "p2p", audit = true, device = identity::short(&listed), name = %device_name, "a device waits to be let in");
                    self.tell_people(news(by, account, What::Waits));
                }
                let words = "Read this number to whoever invited you. They let you in with it.";
                let answer = EnrolAnswer { number, server_name, ..EnrolAnswer::no(e.reference, "waiting", words) };
                (answer, !new && counted)
            }
            Ok(Outcome::AlsoHadIt { by, account }) => {
                self.tell_people(news(by, account, What::AlsoHadIt));
                refuse("used", "Someone else already used this invitation. Tell whoever sent it to you.", &listed)
            }
            Ok(Outcome::No(reason, words)) => refuse(reason, &words, &listed),
            Err(error) => {
                tracing::warn!(target: "p2p", %error, "an invitation couldn't be used");
                refuse("refused", failed, &listed)
            }
        }
    }

    fn listed_now(&self, device: &Device) {
        self.inner
            .devices
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(device.id.clone(), crate::service::Cached { saved: device.last_seen, device: device.clone() });
    }
}

/// Whether the settings let a file be made at all: asked before a password is.
pub fn files_on(settings: &Settings) -> bool {
    settings.enabled && settings.invite_files
}
