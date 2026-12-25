# Private connections

For developers. In the apps and in Settings this is **away from home**, and a connection made this way is a **private connection**; this page calls it by its technical name, peer to peer. It is the design of the feature that lets an app reach a server at home with nothing set up on the router and no machine rented anywhere: what goes over the wire, who is contacted, what is defended against, and how the apps use it. [Remote access](REMOTE.md#private-connections) is the guide for owners.

## Contents

- [What it does](#what-it-does)
- [The layers](#the-layers)
- [Who is contacted](#who-is-contacted)
- [The security model](#the-security-model)
- [On the wire](#on-the-wire)
- [The server's side](#the-servers-side)
- [The app's side](#the-apps-side)
- [Joining by a code](#joining-by-a-code)
- [WittyRelay, and what relays allow](#wittyrelay-and-what-relays-allow)
- [The answer in one line](#the-answer-in-one-line)
- [Simulated networks](#simulated-networks)
- [Browsers](#browsers)
- [Limits](#limits)
- [What isn't done](#what-isnt-done)

## What it does

The server and each app run a [libp2p](https://libp2p.io) node. The server's node has a key pair that it keeps; the public half, written as a libp2p peer ID (`12D3KooW…`), is the server's **connection ID**. An app dials that ID. Whatever path the two find, the connection is encrypted and authenticated to that key from end to end, and the server's ordinary HTTP API is carried inside it, one libp2p stream per HTTP connection. Nothing about the API changes: ranges, server-sent events and WebSockets work as they do at home.

It is off until the owner turns it on. Off, no node exists, no socket is open, nobody is contacted and the router is asked for nothing.

## The layers

Every layer is on when the owner turns the feature on, and each has its own switch; one an owner turns off stays off. The address book (`dht`) is on with the rest because joining by a code needs it, and so does finding a server whose address has changed. What the server puts in it is its peer ID, its addresses and its port, under its own ID, and, while a code is waiting, under the code's key; never anything about media, accounts or what is played. An app tries these in order and uses the best that works. It keeps looking: a relayed connection is replaced by a direct one as soon as one can be made, and a network change starts the search again.

| | Layer | How | Switch |
|---|---|---|---|
| a | Same network | The existing LAN discovery and plain HTTP. Peer to peer isn't involved. An app that is already on a peer-to-peer connection and finds itself on the server's network connects straight to the server's private address | always |
| b | IPv6 | The node listens on IPv6. Home routers still refuse incoming connections, so the router is asked for a pinhole: UPnP `WANIPv6FirewallControl:AddPinhole` | `ipv6` |
| c | A port on the router | The same port for UDP and TCP, asked for with UPnP IGD. Renewed at half the lease, removed on turning off and on shutdown. A router whose own outside address is private or in 100.64.0.0/10 (a second router, CGNAT) is reported as such and its mapping is never announced | `portMap` |
| d | Hole punching | libp2p's DCUtR: a relay introduces the two, both dial each other at the same moment, and both routers let the connection through. QUIC first, TCP as well | `holePunch` |
| e | Relay | Circuit relay v2. See below for which relays carry what | `relay` |

Whether the server can be reached directly is not assumed from a mapping having been made. It is what other nodes found when they dialled back (AutoNAT v2), and Settings shows which addresses were proved, which failed and which nobody has tried yet.

**Finding the server** (rendezvous) is the public IPFS network's Kademlia DHT ("Amino"), in client mode: the server keeps itself known to the DHT servers nearest its ID, and an app asks them where that ID is (`FindPeer`). Apps also remember the addresses the server had last time and the ones an invite carried, try those first, and work with the DHT unreachable as long as one of them still leads somewhere. Switch: `dht`.

**Relays, honestly.** Any public node of the IPFS network that offers relay v2 will hold a place for the server. Those relays pass on 128 kB per connection for two minutes: enough to introduce two nodes and arrange a hole punch, useless for a page, let alone a film. So the app does not send HTTP through them. It waits for the direct connection, asks again if the first try is lost, and otherwise says plainly that no direct connection could be made. A relay that carries a whole connection takes a **relay code**: from a friend whose server can be reached (see [the relay in every server](#the-relay-in-every-server)), or from a [WittyRelay](#wittyrelay-and-what-relays-allow) of your own. While other computers reach the server, or one of its own relays holds a place for it, it asks no public relay for one. With no relay of that kind and a router on either side that defeats hole punching (a symmetric NAT), there is no way through, and the status says so.

## Who is contacted

With the feature on and every layer on. Each row stops with its switch.

| Who | Why | What they learn | Never |
|---|---|---|---|
| The bootstrap nodes, `bootstrap.libp2p.io` (four, run by the libp2p project's sponsors) | The way into the DHT. The server uses it from the start; an app only when the ways it knows to the server haven't worked for two seconds, or when it shows a code to be typed in | The node's ID, its IP address and port, its libp2p agent string (`wittymedia/1`) and the protocols it speaks | Anything about media, accounts or what is played |
| Some dozens of DHT servers: other people's computers, chosen by the DHT by how near their IDs are | Keeping the server findable; looking it up | The same. A DHT server asked "where is this ID?" also sees the IP address of whoever asked | |
| Nodes that dial back (AutoNAT) | Proving reachability | The addresses they were asked to try | |
| Relays | Introducing an app, and for relays with a code carrying the connection | Both ends' IP addresses, when, and how many bytes | The bytes: they are encrypted between the app and the server |
| The home router | Port mapping, IPv6 pinhole | A request on the home network. Nothing leaves the home for it | |

Anyone who knows a connection ID can ask the DHT where that node is and learn its IP address. The ID is therefore given only to signed-in accounts (`GET /api/v2/p2p`), is not in the mDNS announcement, and can be replaced (`POST /api/v2/p2p/rotate`). A crawler that walks the DHT can also list the nodes that speak `/wittymedia/http/1.0.0`, with their IP addresses: that a home runs this software is visible to the network. This is said in the guide.

## The security model

This is remote access to someone's home. The rules:

1. **Everything is authenticated and encrypted to the server's key.** libp2p won't complete a connection to a peer ID without proof of its private key, on any path. A relay or a DHT server can refuse to help or lie about addresses; it can't read, change or impersonate. The app pins the ID it was given.
2. **An app learns the ID only from the server itself**: over a connection it already trusts (`GET /api/v2/p2p`, signed in), or from an invite an adult account made.
3. **Only listed device keys may open an HTTP stream** (`devicesOnly`, on by default). Any node on the network can connect to the server's node, as libp2p requires. A stream on `/wittymedia/http/1.0.0` from a key that isn't on the list is reset before a byte is read. The list is per account, shown with when each device last connected and how, and removing a device closes its connections at once.
4. **Being on the list signs nobody in.** A listed device reaches the sign-in page and nothing more. Passwords, two-factor codes, sign-in limits and lockouts are the same as for anyone on the internet.
5. **A peer-to-peer request is always "from the internet".** The classic mistake in a tunnel is that requests come out of it looking local: from 127.0.0.1, or from the home network. Here the answer is `Internet` whatever the address, the forwarded headers, or the owner's lists of home networks and trusted proxies say.
6. **Everything that applies away from home applies**: the gate (let in only while the feature is on), the limits on resolution and bitrate, the connection limits, sessions that only work at home, the hiding of the version from strangers.
7. **Nothing is asked of the router unless the owner turned the feature on, and the port-mapping layer with it.**
8. **Invites** are 128 random bits and are kept only as a hash. A link or a code works once, for fifteen minutes, and dies with the sign-in that made it. A `.wittyrelay` file works for as long and as many devices as its maker chose (an hour to 30 days, 1 to 20 devices); [Invitations](#invitations) says what holds it in. One that signs a device in as an administrator is made only with that administrator's password (and two-factor code) typed again, as approving a device at home is. Showing one is the single thing an unlisted key may do, and tries are limited (5 a minute per key, 10 per address, 60 in all).
9. **The log** records the feature being turned on or off, a device added (by whom, from where, how), a device removed, an invite made, an invite refused and why, and the key being replaced.

What it doesn't defend against: a stolen device (remove it from the list, and sign it out); an attacker who is on the list and has a password; traffic analysis by a relay (it sees sizes and times); the IP address of the home being learnt by anyone who has the ID; bugs in libp2p or this code, none of which has had an independent audit.

**Hiding a server in the address book (CVE-2023-26248).** A public Kademlia DHT can be made to hide a record: whoever runs enough DHT servers with IDs close to a key can answer every lookup for it with nothing ([the paper](https://arxiv.org/abs/2307.12212)). It is how such a DHT works, and no fix exists. Here the DHT only finds things, so this is the worst it can do: someone who knows a server's connection ID could stop apps finding the server through the address book, or hide community relays. It can't give a device the wrong server (every connection is proved against the server's key), and it doesn't stop an app that tries the addresses it remembers or an invite carried, which it does first. A join code's key comes from the code through Argon2id, so it can't be targeted before the code is typed in. The address book layer has its own switch (`dht`).

## On the wire

Protocol IDs, all under `/wittymedia/`:

| ID | What |
|---|---|
| `/wittymedia/http/1.0.0` | HTTP/1.1, as on a TCP connection: one request and its answer on each stream. The server reads no `Forwarded` or `X-Forwarded-*` header on it |
| `/wittymedia/web/1.0.0` | The same for a web page, whose data channels can't tell the sender to wait: in frames of a byte (0 data, 1 more may be sent, 2 the end) and a 4-byte big-endian length or amount, with 2 MiB allowed at first |
| `/wittymedia/meet/1.0.0` | A web page that came through a relay says from which addresses it is seen (`{v, seen}`), the server answers with its own (`{v, addrs}`) and opens its router for the page for six seconds. Listed devices only, once in half a minute |
| `/wittymedia/enrol/1.0.0` | One request and one answer, each a 4-byte big-endian length and that many bytes of JSON (at most 4 kB), then the stream ends |
| `/wittymedia/join/1.0.0` | Four messages in the same framing as enrolment: see [joining by a code](#joining-by-a-code) |
| `/wittymedia/relay-info/1.0.0` | Answered by every relay that carries whole connections: one `RelayOffer`, in enrolment's framing. See [WittyRelay](#wittyrelay-and-what-relays-allow) |
| `/wittyrelay/register/1.0.0` | WittyRelay, alone or in a server: a server registers and lists its devices |

Enrolment: `{"v":1,"secret":"…","name":"Kate's phone","platform":"android"}` is answered with `{"ok":true,"code":"123456","serverName":"…","addrs":["/ip4/…"]}` or `{"ok":false,"reason":"waiting|wrong|used|expired|too-many-tries|refused|off","error":"…","number":"…"}`. `waiting` means that somebody has to say yes first: the device shows `number` (six digits) and asks again on the same connection; the server holds each of those for up to 15 seconds, so the yes is heard at once. `code` signs the device in as the profile the invite was for, once, within five minutes: the app redeems it at `POST /api/v2/pairings/redeem` over the new connection, like a code typed on a TV.

An **invite link**: `wittymedia://p2p/<connection ID>?s=<secret>&n=<server name>&a=<multiaddr>&a=…&w=<hash>&w=…`, with at most six addresses, so it fits a QR code a phone reads easily. `w` is for browsers: the hash of the server's certificate for them, and those of the relays named, each after the last eight characters of the relay's ID and a dot. The addresses are hints and nothing in the link is trusted: the ID is what gets dialled and proved.

Keys are Ed25519. An ID is the libp2p peer ID of the public key (identity multihash, base58btc: always `12D3KooW` and 44 more characters). Other key types are refused. A key is kept as its 32-byte seed in base64.

## The server's side

| Route | Who | What |
|---|---|---|
| `GET /api/v2/p2p` | signed in | `{enabled, serverId, addrs, devicesOnly, layers, staticRelays, serverName}`, and `enrolled` for `?device=<id>` |
| `GET /api/v2/p2p/devices` | signed in | Own devices; `?all=1` everyone's, for an admin |
| `POST /api/v2/p2p/devices` | signed in | `{id, name, platform}`: puts the calling device's key on the list |
| `DELETE /api/v2/p2p/devices/{id}` | signed in | Own; anyone's for an admin. Closes its connections |
| `GET`, `DELETE /api/v2/p2p/invitations` | adult | Every way in that was made, of every kind, with who used it and who waits; `DELETE` takes back all that are open |
| `POST /api/v2/p2p/invitations/file` | adult | Makes a `.wittyrelay` file. The file and its password are in the answer and are kept nowhere |
| `POST /api/v2/p2p/invitations/{id}/answer` | adult | Lets in a device that waits, with the number it shows, or turns it away |
| `DELETE /api/v2/p2p/invitations/{id}` | adult | Takes one back; `?devices=true` also removes the devices it let in |
| `POST /api/v2/p2p/invite` | adult | `{userId, password, twoFactorCode}` → `{link, expiresInSec}`; the password (and code) only for an invite that signs a device in as an administrator |
| `POST /api/v2/p2p/join` | adult | `{code, userId, password, twoFactorCode}` → `{expiresInSec, user}`: the code a device away from home is showing |
| `GET` / `PUT /api/v2/p2p/settings` | admin | The settings and who is contacted |
| `GET /api/v2/p2p/status` | admin | The state |
| `POST /api/v2/p2p/test` | admin | The connection test |
| `POST /api/v2/p2p/rotate` | admin, with password | A new key and ID |

## The app's side

An app does three things:

1. **Once, while it reaches the server some other way and is signed in**: make a key, ask `GET /api/v2/p2p?device=<its ID>`, and if `enabled` and not `enrolled`, `POST /api/v2/p2p/devices`. Keep `serverId` and `addrs`.
2. **When the server can't be reached directly**: start a connector with the key, the server's ID and the kept addresses. It answers with a port and a secret. The server is now at `http://127.0.0.1:<port>`, for requests that carry the secret in the header `X-Witty-Connect` or a cookie named `wittyconnect`. Requests wait while the server is being found; a failure comes back as `502` with the reason in words (`X-Witty-Connect-Error: 1`).
3. **Or, from an invite**: start the connector with the invite's ID and addresses, enrol with its secret, and redeem the code that comes back.

The connector reports its path (`connecting`, `offline`, `local`, `direct`, `relayed`, with `community` for a relay that carries data) so the app can show it; a relayed connection must be shown as one. It reconnects by itself with a wait that doubles from one second to a minute, and at once when told the network changed. When a relayed connection becomes direct, idle HTTP connections on the relay are closed, so the next request (the next HLS segment, the next range) goes direct while the one in flight finishes where it is.

The local address is bound to 127.0.0.1 only, on a random port (or the one asked for, if free). It refuses requests whose `Host` isn't `127.0.0.1`, `localhost` or a name under `.localhost` on that port, which stops a web page elsewhere from reaching it through a DNS name of its own, and requests without the secret, which stops other programs on the device.

## Invitations

A link, a QR code, a code typed in from a device and a `.wittyrelay` file are the same thing underneath: one entry in one list, and one place in the server that lets a device in with it. What a file holds and how it is locked is written down in [WittyRelay's FILE.md](https://github.com/wittywilla/WittyRelay/blob/testing/docs/FILE.md).

- **Asking first.** A device that shows an invitation that asks isn't on the list yet. It shows six digits, and whoever made the invitation (or an administrator) types them under **Away from home**. The name a device gives itself proves nothing; the number does. Three wrong numbers turn a device away, and three devices can wait on one invitation.
- **Locked with words.** A file for more than a day, for several devices, that doesn't ask first, or for an administrator's profile is locked with six words the server makes, because whoever has a file can guess at its password unseen. For others a person may choose their own (at least 12 characters, and hard to guess) or none. A file for an administrator also works once and always asks.
- **Used twice.** When somebody shows an invitation that another device has used up, its maker and the administrators are told, since one of the two may not be who was meant.
- **Taking back.** One, or all that are open, at once; with the devices that came in, if wanted. Removing a device ends the invitation it came with. For a device that was lost, everything it let in and every invitation made on it can go with it. A device an administrator removed from somebody else's account stays out until an administrator invites it.
- **Where the owner decides.** `inviteFiles` turns files off, and `inviteAsks` lets only administrators say yes to devices that come with one. Used invitations stay in the list for 30 days.

## Joining by a code

An invite link is long, and a TV has no keyboard worth the name and no camera. At home that doesn't matter: the TV shows a sign-in code, someone approves it, and the app puts the device on the list by itself. A TV that has never been at home with its server (taken to a holiday house, bought for a relative) knows nothing about the server at all, and has no way to be told.

So the TV makes up a short code, eight letters and digits from an alphabet with nothing that reads as something else across a room (`K7QM-2XHD`), and shows it. Someone signed in types it into a phone app that is signed in to the server (`POST /api/v2/p2p/join`). Then:

1. Both ends turn the code into two keys with Argon2id (2 passes over 32 MB): one to look each other up by, one to prove they know the code. The hour in which the code is typed is part of it, so a table of all codes made beforehand is worth nothing; the TV looks under the hours around its own clock.
2. The server announces itself in the address book under the first key: a provider record, as community relays use under theirs. The TV, which has been asking the address book who is under that key every few seconds, learns the server's connection ID and addresses.
3. The TV connects and opens `/wittymedia/join/1.0.0`. It sends the lookup key and 16 random bytes. The server answers with 16 of its own and an HMAC-SHA-256, under the second key, over both random numbers and both ends' IDs (which libp2p has already proved). The TV checks it, and only then sends its own. The server checks that, and from there does exactly what it does for an invite: the code stands for an invite made when it was typed in, which never leaves the server.
4. The answer is enrolment's, with the server's ID beside it: the TV starts an ordinary connection and redeems the sign-in code.

What a stranger can do with it. The address book's computers see the lookup key, and anyone can announce themselves under it. A node that does is sent a random number and nothing else, since it can't make the proof, and the TV doesn't ask it twice. Working the code out from the lookup key, or from the server's proof, costs an Argon2id run per guess over 40 bits: centuries of computing for a code that is good for fifteen minutes and once. Guessing at the server itself shares the limits on invites (5 tries a minute per key, 10 per address, 60 in all), and three wrong proofs for one code give that code up. A proof heard on one connection is no use on another, because both IDs and both random numbers are in it.

What it gives whoever shows the code: a place on the list and a sign-in as the account that typed it (or a Kids or Guest profile it manages). So the same rule as approving a TV at home: signing a device in as an administrator takes the administrator's password again, and the page says to type in only a code you can see on your own device. It needs the address book layer, since that is how the TV finds the server, and says so when it is off (409). Sixteen codes can be waiting at once.

## Setting up a TV from a phone beside it

The same code on the same screen also works without the server knowing it: a phone or computer on the TV's network hands the TV an invitation. The apps start the helper's `give` mode, and the TV's `join` answers it. Nothing passes through a relay or the address book, and it works without the internet.

1. The TV shows its code, and a QR code that also holds its ID and its address on this network. While the code is shown, and only then, it can be found by mDNS and answers `/wittymedia/tv/1.0.0`. It announces itself as the service `_p2p._udp`, with each address as `dnsaddr=<address>/p2p/<ID>` in the TXT record. On Apple's systems the app does that through Bonjour, and the other end looks through it too (`systemNearby`).
2. The phone tries the typed code on each TV it finds nearby, once each; with the QR code it goes straight to that TV. Only addresses of a home network are ever contacted.
3. Both agree on a key from the code with SPAKE2 ([RustCrypto's crate](https://github.com/RustCrypto/PAKEs), which hasn't been audited), bound to both ends' IDs, which the encrypted connection has proved. A wrong code is one guess and teaches nothing. A code takes ten tries, counted before the TV answers; after that it works only when typed into a server.
4. Both show one of 64 pictures and four digits. They come from a random number of each end, fixed by its hash before the other's was seen, so somebody in between who read the code off the screen can't make them match.
5. The person says on the phone that they are the same, and the phone sends an open `.wittyrelay` file (from the server: `POST /api/v2/p2p/invitations/file` with `tv`, good once, for five minutes) or, for a server used only at home, its address and a one-time sign-in code. A locked file's password is typed on the phone and goes with the file over the same encrypted connection, so the TV can open it (`password` beside `file`); the TV never asks for it.
6. The TV says whose server it is and takes it only when OK is pressed on its remote. Then it goes on as with any file.

If the phone finds no TV with that code, the TV is on another network: the app gives the code to the server instead (`POST /api/v2/p2p/join`, above), and the person notices no difference.

## WittyRelay, and what relays allow

**The gap.** With hole punching defeated on either side (a symmetric NAT, CGNAT on both ends, a network that lets no UDP out), there was no way through. **WittyRelay** ([its own repository](https://github.com/wittywilla/WittyRelay)) fills it: a small service, run by the owner or someone they trust in Docker, and later as a hosted service that is planned to be free.

**Why circuit relay v2 and not TURN.** Both ends already speak circuit relay v2; the relayed connection is the same end-to-end encrypted libp2p connection, pinned to the server's key; the apps already switch from a relay to a direct connection the moment hole punching succeeds. TURN would mean a second way of connecting in every app, with credentials of its own, for the same result. WittyRelay is libp2p's relay with what a relay run for other people needs:

| | How |
|---|---|
| Servers register | `/wittyrelay/register/1.0.0`: one request (`{v, key, name, devices}`), one answer (`{ok, reason, error, ttlSec, offer, retryAfterSec}`), in enrolment's framing, at most 64 kB. The server's ID is proved by the connection; the access key (if the relay needs one) goes only over that encrypted stream to the pinned relay ID, and is compared in constant time. Only a registered server holds a place (the relay's `AllowReserve`) |
| Devices are the server's word | The registration lists the device IDs that may come through; the relay's `AllowConnect` lets only those reach the server. It is renewed every five minutes and at once when the list changes, and forgotten fifteen minutes after it was last heard. These are the short-lived grants: issued by the server, which is the only one that knows its devices, and pushed rather than carried by the apps, so the apps need nothing new and a removed device loses the relay within minutes |
| Limits said first | `/wittymedia/relay-info/1.0.0` answers a `RelayOffer`: speed per connection and in all, picture height, data and minutes per connection, servers and connections per server, access (open or key), and the operator's name and note. Any relay that carries whole connections answers it. A registration's answer carries the same |
| Speed | The relay paces each relayed connection and all of them together |
| Each relay on its own | Every WittyRelay has a registration loop of its own, so one that is slow or gone holds up neither the others, nor an invite waiting for its device to be listed, nor the node's search for public relays. When the connection to a relay drops (a relay restarting forgets every registration and place), the server registers again two seconds later instead of at the renewal. A relay that can't be reached is tried again after 10 s, then twice as long each time, up to 5 minutes. A `busy` answer is retried when its `retryAfterSec` says (WittyRelay 0.3.0; kept between 5 s and 10 minutes, and 65 s without it), and the list isn't sent again before then. A wrong access key (`key`), a relay with registration off (`off`) or a request it can't read (`bad`) is retried only at the renewal: a change to the list of devices doesn't send it again. An invite that runs out unused leaves the relay's list at the next renewal, not with a registration of its own |
| Place | The server reserves its place on its own WittyRelays itself, renewed with each registration, and announces the circuit addresses, rather than waiting for AutoNAT to say it is private: with the address book off or few peers about, that may never happen |
| Invites away from home | A device that has never met the server isn't on the list, and its key is made on the device, so the server can't list it before it shows an invite. Each invite therefore has a key of its own, the **enrol key**, made from its secret (SHA-256 of a label and the secret). The server lists it with its relays while the invite is open, and takes it off when the invite is used, spent by the code beside it, or runs out. The app connects with it only to show the invite, naming its own key and signing for it (`EnrolRequest.device`, `deviceSig` over `"wittymedia enrol for v1
"`, the server's ID and the enrol key). The server lists that key, never the enrol key, and only if the invite came from the enrol key itself. The relay's rule doesn't change. The relay hears of these keys in a list of their own (`invites`) and gives each at most three connections of two minutes and 256 KB, and all of them together never more than half of the server's, so nobody who holds an invite can keep the server's devices out. The enrol key gets whoever holds the invite no more than the invite does: with **Only paired devices** on (`devicesOnly`, the default) the server answers an unlisted key nothing but enrolment; with it off, also the sign-in page, as for any key, which still needs a password. The helper tries the device's own key first and uses the enrol key only when that can't get through |

## Relays for everybody

A relay may take servers it has no code for ([how to run one](https://github.com/wittywilla/WittyRelay/blob/testing/docs/PUBLIC.md)). Its code is an ordinary relay code whose key is sixteen zero bytes.

- **Nobody is contacted before the owner presses the switch** (`publicRelay`), except the page the list comes from.
- **Registering** sends no key and no server name. The first answer is a puzzle (`reason: "puzzle"`, `puzzle{seed, bits}`), about a second of work; the solution goes in `proof` and is good for one to two months.
- **`standing`** in each answer says how much of the month's amount is used, and whether the relay is slow or only introduces now. `GET /api/v2/p2p/relays` gives it as `public`.
- **The nearest.** Up to twelve relays of the list are connected to, and the two that answer first are used. One that refuses this server, or is away for a while, makes room for another and is left alone for half an hour.
- **The list** is a signed file (`wittyrelay list-sign`). The server checks the signature and the date, takes no older list after a newer one, and takes no relay with a key in its code. This program comes with no list and no key to check one with. Whoever keeps their own sets `WITTY_PUBLIC_RELAYS` (an address or a file, read once a day while private connections are on) and `WITTY_PUBLIC_RELAYS_KEY` (the public half).

## The relay in every server

A server that can be reached from outside can be the way in for a friend's server that can't. WittyRelay is therefore part of the connection helper: it uses the same port and connection, starts switched on (`relayOn`), and does nothing until the administrator makes a **relay code** under Settings, Relay. Without a code nobody is let in and nothing is offered, so it is never an open relay.

- A code names the server's ID, its port, where it is on the internet, and a random key of its own. It lets in as many servers as was chosen (1 to 20). The friend adds it under Settings, Away from home, Add a relay.
- Taking a code back cuts off the servers that came in with it at once.
- What passes stays end-to-end encrypted between the friend's server and their devices.
- `shareKbps` is the most speed for everyone together (8 Mbit/s to begin with) and `shareMaxHeight` the largest picture (720 lines).
- A code can't be made while nothing has shown that the server can be reached from outside: it would lead nowhere. A relay in a home nobody can reach doesn't help its own people get in either; what does is an opened port, IPv6, or a relay somewhere else.

`GET /api/v2/p2p/relay` says how it is used; `POST /api/v2/p2p/relay/codes` makes a code, `GET` and `DELETE /api/v2/p2p/relay/codes/{id}` show it again and take it back.

## The answer in one line

`verdict` in `GET /api/v2/p2p/status` and the connection test is the page's headline, worked out from the status without asking the network: *Direct connection works* (reached from outside, or a router hole punching works with), *Connections will go through your relay*, *Your network blocks direct connections; away from home, devices need your own WittyRelay* (a symmetric NAT, or a shared address with no hole punching), *This server can't reach the internet for private connections*, or *Still finding out*, each with what to do.

## Simulated networks

`scripts/pairing-lab/` runs the server, a phone and a WittyRelay across simulated networks: see [its README](../scripts/pairing-lab/README.md).

## Browsers

A web page can't open a UDP socket or a raw TCP one, so the web client can't be a node like the apps are. So: **from away, peer-to-peer connections need the app.** Someone who wants a browser on a computer they can't install the app on needs one of the other ways in [Remote access](REMOTE.md).

## Limits

| What | Limit |
|---|---|
| Devices on the list | 32 per account, 512 in all |
| HTTP connections open per device | 48 |
| Connections in all | The server's own, shared with its other ports |
| Through a relay | 4 Mbit/s by default (`relayKbps`), paced by the server; plus the limits for viewers away from home |
| Invitations open at once | 16 for each account, 64 in all |
| Invites and codes made by one account | 10 in 10 minutes |
| WittyRelays | 4; registration renewed every 5 minutes, forgotten by the relay after 15 |
| Codes waiting for their device | 16; each 15 minutes, once, and given up after 3 wrong proofs |
| Enrolment tries | 5 a minute per key, 10 per address, 60 in all |
| As a relay for friends' servers | 32 servers, 4 from one address, 8 connections each; 50 codes |
| Timeouts | 15 s for request headers, 120 s idle |

## What isn't done

- **WittyRelay has been run only on simulated networks and in Docker on one machine** (see [Simulated networks](#simulated-networks)), not on a rented server with a device on a real mobile network.
- **Not tried across two real home routers.**
- **Game streaming** (WebRTC, Moonlight) doesn't go through the connection: it has its own transports. Everything on HTTP does.

---

<sub>WittyMediaServer documentation</sub>
