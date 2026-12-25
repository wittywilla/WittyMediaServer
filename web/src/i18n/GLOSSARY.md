# Words the app uses

One word for each thing, in English and in every translation. Translate a word the same way everywhere. Names in
**bold italics** are never translated: WittyMediaServer, WittyTV, WittyRelay, WittyTuner and the other module names.

| Say | It means | Don't say |
| --- | --- | --- |
| server | The WittyMediaServer you run and everyone connects to | instance, host (a host leads a watch party), backend |
| account | What someone signs in to: a name, a password or none, and a role (administrator, adult, kid, guest) | user, member, login |
| profile | An account as it's picked and shown: "Who's watching?", its picture, limits and history | user, persona |
| Kids profile | A profile held to age limits | child account, kid's account |
| administrator | The role that runs the server | admin, owner ("owner" is only the person in the legal notice) |
| sign in, sign out, sign-in (noun) | Proving who you are, and leaving | log in, login, log out |
| two-step sign-in | A password and then a code | two-factor, 2FA, MFA |
| authenticator app | The app that shows the six-digit code | OTP app |
| recovery code | A one-time code for a lost phone | backup code |
| parents' PIN | The PIN that lets a parent past a kid's limits | parental code, admin PIN |
| library | A named set of folders of one kind | collection (see below), source |
| collection | A list of titles someone made | group, set |
| playlist | A list that plays in order | queue (the queue is what plays next now) |
| title | One thing in a library: a film, show, album, book or game | item, entry, asset |
| film | A feature film | movie (only in product names such as The Movie Database) |
| show | A series of episodes | series, programme (a programme is one broadcast on a channel) |
| channel | A TV or radio channel, or a creator's channel | station (only for radio stations) |
| release channel | Which builds are installed: nightly, testing, alpha, beta, stable | track, ring; "channel" alone |
| module | An add-on installed from a module store | plugin, add-on, extension ("extension" is a file name's ending) |
| module store | Where modules come from | catalogue, repository, marketplace |
| look | A complete design of the app, chosen in Appearance | skin, style, experience |
| theme | The colours and corners of a look, light or dark | skin, colour scheme |
| layout | Where the parts of a page or the frame go | arrangement |
| watch party | Watching together, in step | sync room, session |
| the host | Who controls a watch party | leader |
| device | A phone, TV, computer or browser | client, endpoint |
| app | A WittyMediaServer app on a device | client |
| code | A short code typed to connect or sign in | token, key |
| invitation | What lets a device in | ticket, pass |
| backup, restore | A ZIP of the server's data, and bringing it back | export (that's metadata or a theme) |
| scan | Reading a library's folders | index, crawl |
| match | Saying which film or show a file is | identify |

## Writing a sentence

- One sentence is one message, with `{names}` for what's filled in. Never join translated pieces; for a link or a name
  inside a sentence use `linked()` or `sentenceLink()` (`ui/`), and get the link's words with `tg()`.
- A count uses `tn('{count} file', '{count} files', n)`.
- Don't put a translated word into a `{name}` slot where the sentence's grammar depends on it ("Delete this {kind}?"):
  write one sentence for each.
