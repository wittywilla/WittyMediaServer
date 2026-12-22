# Game PCs

Play the games on any PC running Sunshine, in your browser or the app, through this server. This guide covers setting up a PC, pairing it, playing, sharing it with other people, and reaching it away from home.

Two modules do this, and they do different things:

| | What it does | Who it's for | On by default |
|---|---|---|---|
| **WittyCouch** | Plays the games on any PC running Sunshine, yours or a friend's. The page is **Game PCs** | Adult profiles with no limits set, and admins | Yes |
| **WittyRigs** | Hosts demanding PC games on this server's own hardware. It isn't a way to reach other PCs | An admin whose server has a good graphics card | No |

To play console games on the server itself, see [Games](GAMES.md).

## Before you start

- **The PC needs Sunshine,** a free program from LizardByte that shares a PC's games. Whoever owns the PC installs it. Sunshine isn't part of this server.

### Install Sunshine on the PC

1. Download Sunshine from [its releases page](https://github.com/LizardByte/Sunshine/releases/latest). On Windows, choose `Sunshine-Windows-AMD64-installer.msi`. Linux and Mac versions are there too.
2. Install it. Windows asks for permission, as it sets itself up as a service and adds a virtual controller driver.
3. On that PC, open `https://localhost:47990`. Your browser warns about the certificate, which is normal here. Choose a user name and password for Sunshine, and keep them somewhere safe.

## Add and pair a PC


![The Game PCs page in Settings](images/settings-couch.webp)
*Settings, Game PCs, on a server with none added yet.*
1. Open **Game PCs** in the menu.
2. Press **Find PCs on the network**, then **Add** beside the PC. If it doesn't appear, type its address under **Or type its address**, such as `192.168.1.20` or a friend's address, and press **Add**.
3. Open the PC from the list and press **Pair this PC**. A PIN appears.
4. On that PC, open Sunshine at `https://localhost:47990`, go to **PIN**, and type it. The page sees it by itself, and the PC's games appear.

Pair on a network you trust: someone listening could work out the PIN. Each PC pairs once, and your pairings are yours alone. One account's pairing can't be used by another.

**Remove** takes a PC off your list. To finish, remove this device from the paired devices in Sunshine on that PC.

## Play


![The Game PCs page, listing PCs to play on](images/couch-page.webp)
*Game PCs, on a server with none added yet.*
1. On the PC's page, press a game.
2. Choose **Picture**, **Frames a second** and **Quality**, then press **Play**. Your choices are remembered on this device.

The picture size is fixed for a stream, so changing it means starting again.

Click the picture for keyboard and mouse. `Esc` gives them back. Controllers work once a button has been pressed. Most browsers only show controllers to secure pages, so on plain `http://` use https, or `localhost` on the same computer. See [Remote access](REMOTE.md).

Press **Menu** for **Back to the game**, **Show the on-screen controller**, **Leave it running on the PC** and **Close the game**. A game you left running says **Running now: pick up where it is** on its tile. **Close what's running** on the PC's page ends it.

Sunshine's desktop app hands over the whole computer, so it's set apart behind **Show the PC's desktop too**. Keyboard and mouse can often get out of a game to the desktop as well, and Sunshine has no way to limit that.

**Wake it up** appears when a PC is asleep. Wake-on-LAN has to be on in that PC's BIOS and network adapter, it usually needs a wired connection, and Sunshine has to start with the PC. It's never offered for a PC over the internet.

## What each device gets

"In the page" means WittyCouch's own client, with nothing more to install. The Moonlight app, from the Moonlight project, is the fallback where a page can't play.

| Device | What Play does | Needs |
|---|---|---|
| **Computer or Chromebook, in a browser** | Plays in the page | Pairing the PC once |
| **WittyMediaClient on a computer** | Plays in the page. Starting Moonlight is the fallback | Nothing more |
| **Android phone or tablet, in the app** | Plays in a web view, with **Open in Moonlight instead** as a second choice | Nothing more |
| **Android phone or tablet, in a browser** | Plays in the page, with an on-screen controller | Nothing more |
| **iPhone or iPad, in the app** | Plays in a web view | Nothing more |
| **iPhone or iPad, in Safari** | Plays in the page | Nothing more |
| **Android TV, Google TV, Fire TV, in the app** | Moonlight first, then **Play in this app instead** | Moonlight, paired once |
| **Apple TV, in the app** | **Start on** the PC, then open Moonlight and press Resume. tvOS has no web view | Moonlight, paired once |
| **Older TV browsers, LG webOS, Samsung Tizen** | Not expected to work in a page | Moonlight has community versions, opened by hand |
| **Xbox, PlayStation, Switch, Roku** | Doesn't work from this server | Moonlight has community versions for some |

### Using the Moonlight app instead

When a game's page can't play here, it lists what works on your device: **Open in Moonlight**, **Copy the Moonlight command**, or the steps to open it yourself. Moonlight is a free, separate app with its own license and source. The page links to where to get it. It pairs once with the PC: Moonlight shows a PIN, and it goes into Sunshine.

**A paired Moonlight app can reach everything on that PC, including things hidden from your library,** and this server can't limit it. Only pair devices you'd hand the PC's keyboard to.

## Share a PC with everyone

An admin can pair a PC once for everyone. Its games become a library, and every access rule applies to them. That's how to give a child one game without giving them the PC.

1. Open **Settings → Game PCs**, and go to **Share a PC with this server's people**.
2. Press **Find PCs on my network**, or type its address and press **Add this PC**.
3. Press **Pair this PC**, and type the PIN into Sunshine on that PC.
4. Under **What shows in your library**, tick what to **Show**. Desktop apps start hidden.

Anyone who can see the library can play what's shown. Kids and Guest profiles see nothing until you give them a game in **Profiles**. **Read its games again** picks up changes in Sunshine.

Access is checked when a stream starts: if you take a game away from someone, a stream that has already begun carries on until it ends.

**Pair a Moonlight app from here** types a device's PIN without walking to the PC. It takes Sunshine's user name and password, which go straight to that PC for this one request and aren't saved. **Address away from home** is for Moonlight apps on a private network.

## Who may connect

This feature makes your server connect wherever a person says, so it's yours to decide. It only ever speaks this one protocol. Open **Settings → Game PCs**:

| Setting | Default | Why |
|---|---|---|
| **Who can use it** | **Adult profiles with no limits set**, and admins | A PC's desktop is outside anything age limits can reach. The other choices are **Everyone, Kids and Guest profiles too** and **Admins only** |
| **PCs on this server's own network** | On | Your own PC at home |
| **PCs over the internet, such as a friend's** | On | Turn it off if this server shouldn't make outside connections for people |
| **Ports other than Sunshine's usual one** | Off | Off makes it harder to use this to look for what's open on a network. Admins can always |
| **Streams at once** | 2 | Each stream passes through this server at up to its full bitrate |

This machine's own address is only for admins. Link-local and multicast addresses aren't reachable by anyone.

Connecting to a stranger's PC has a risk of its own, so keep **over the internet** to people you trust.

## Away from home

Only this server is reached, and it reaches the PC, so a PC at home doesn't need to be opened to the internet.

| You are | The PC is | What it takes |
|---|---|---|
| Away | At home with the server | [Remote access](REMOTE.md), and under **Reaching browsers away from home**, a **UDP port** forwarded to the server and **This server's public address**. Without those, a **STUN server** can often find a way |
| Anywhere | Elsewhere, such as a friend's | That PC's owner has to make it reachable from this server. A private network such as Tailscale or ZeroTier is much safer than forwarding |
| Using the Moonlight app, away | At home | A private network on both ends. Put the PC's private address in **Address away from home** |

**Don't forward Sunshine's own ports:** that puts the PC on the internet for anyone who finds it. **Never forward port 47990,** its web interface, which can run commands on that PC.

Streams need UDP. If a network blocks it, there's no WebSocket fallback yet, and the page says it couldn't connect.

## Host games on this server: WittyRigs

Most servers don't need this. It's for playing demanding PC games installed on this server itself, using this machine's graphics card. To play on other PCs, use **Game PCs**.

![The WittyRigs page in Settings](images/settings-wittyrigs.webp)
*Settings, WittyRigs.*

It streams this machine's screen, and everything on it, to whoever plays, and adds a service and virtual controller drivers. It needs a good graphics card, and a screen or a virtual one. Anyone you give a game from it can often get from that game to this machine's desktop.

1. Install Sunshine on this machine, as above.
2. Open **Settings → WittyRigs**, under Advanced. Press **Turn on**, read what it says, and press **Turn it on**.
3. Pair it and choose what shows, as for a shared PC.

**Turn off and remove its library** undoes it.

## Limits

- No WebSocket fallback when UDP is blocked, and the bitrate doesn't adapt as the network changes.
- H.264 only, and stereo sound only.
- A person's streams go through this server, so its network speed is the limit. It doesn't decode anything, so a small server can carry a large stream.
- Removing a PC here leaves this account on the PC's paired list. Sunshine has to remove it, on the PC.

---

<sub>WittyMediaServer documentation</sub>
