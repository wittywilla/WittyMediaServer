# Parity: Web app pages

Part of [the parity inventory](../PARITY.md): what WittyMediaServer 0.9 does, row by row, and who rebuilds it in Rust. The columns and the status words are explained there.

## Web app pages

Covers web/src/App.tsx (router and shell routes), web/src/pages/ (home, library and item and show pages, search, you, review, collections, auth, pair, away, shared, audio, podcasts, radio, fix matches, profiles, logs, help, design, music online, transcoding, setup/, settings/ including menu/, store/, logs/ and the page editor under pages/), web/src/pages/library/, web/src/pages/music/, web/src/pages/creators/, web/src/pages/tv/ (module WittyTuner), and the page-level dialogs and panels in web/src/components/. Not yet covered: web/src/pages/remote/, web/src/pages/tvmode/, web/src/audio/ and web/src/canvas/ (see Not sure).

| ID | Feature | Options and variants | Go source | Go test | Rust owner | Status | Rust test |
|---|---|---|---|---|---|---|---|
| WEB-001 | `GET /` (home page, server-driven by SDUI when the server sends it) | Featured hero; Your libraries; Jump back in; On TV now; Recommended for you; Next up; each view-* and recent-* hub row; Can’t decide? shuffle; hidden sections stay out of view until shown again | web/src/pages/HomePage.tsx:31-110; web/src/App.tsx:285 | none | web | partial | WMS#1100 web `npm run test:screens`: home-desktop, home-phone, home-tablet, home-tv-hd, home-tv-4k, home-web-narrow, home-evening-row, home-evening-row-morning, home-live-tv-off, home-kids-variant |
| WEB-002 | Home data load (`GET /api/home`), retried every 5 seconds while the server is unreachable | on success the page draws; on failure a problem card (“Can’t reach your server” when offline, otherwise “Home didn’t load” with the message) | web/src/pages/HomePage.tsx:40-50,191-202 | none | web | todo |  |
| WEB-003 | Recommendations (`GET /api/me/recommended`) | shown only when the server returns items | web/src/pages/HomePage.tsx:60-61,76 | none | web | todo |  |
| WEB-004 | Customize home | edit mode on; off (Done) | web/src/pages/HomePage.tsx:111-158 | none | web | partial | WMS#1100 web `npm run test:screens`: home-personal-order, home-personal-locked, home-personal-not-allowed; WMS#1100 web src/sdui/logic.test.mjs: customise. Saving is LAY-228 |
| WEB-005 | Customize home | drag and drop with the mouse or touch | web/src/pages/HomePage.tsx:136-139 | none | web | todo |  |
| WEB-006 | Customize home | up; down | web/src/pages/HomePage.tsx:144-145 | none | web | partial | WMS#1100 web src/sdui/logic.test.mjs: customise: move, hide and pin. Saving is LAY-228 |
| WEB-007 | Customize home | show; hide (kept in the layout) | web/src/pages/HomePage.tsx:103,146 | none | web | partial | WMS#1100 web `npm run test:screens`: home-personal-order; WMS#1100 web src/sdui/logic.test.mjs: customise. Saving is LAY-228 |
| WEB-008 | Customize home | one button | web/src/pages/HomePage.tsx:116 | none | web | todo |  |
| WEB-009 | Customize home | follows the person to every device; failure shows “Could not save the layout” | web/src/pages/HomePage.tsx:52-57,92-97 | none | web | todo |  |
| WEB-010 | Welcome screen on a server with no libraries | for an administrator: the add-library form (AddLibrary); for everyone else: a text saying to ask whoever runs the server; Getting started help link | web/src/pages/HomePage.tsx:107,175-188 | none | web | partial | WMS#1100 web `npm run test:screens`: home-no-libraries, home-admin-setup |
| WEB-011 | Empty-home card (libraries exist but nothing to show) | wording differs while a scan runs; administrators get “Open library settings” (to /settings/libraries) when no scan is running | web/src/pages/HomePage.tsx:123-130 | none | web | partial | WMS#1100 web `npm run test:screens`: empty-actions-admin-desktop, empty-actions-adult-desktop |
| WEB-012 | Greeting above the home page | morning, afternoon or evening, with or without the person’s name; hidden when the Featured hero is shown and not hidden | web/src/pages/HomePage.tsx:122,162-172 | none | web | todo |  |
| WEB-013 | Featured hero | turns when more than one; paused when the person prefers reduced motion at start; holds while the pointer or keyboard focus is on it | web/src/pages/HomePage.tsx:282-299 | none | web | partial | WMS#1100 web `npm run test:screens`: home-desktop, home-reduced-motion, home-hero-peek-phone |
| WEB-014 | Featured hero | pause; play | web/src/pages/HomePage.tsx:323 | none | web | todo |  |
| WEB-015 | Featured hero | one dot per title; current one marked | web/src/pages/HomePage.tsx:324 | none | web | partial | WMS#1100 web `npm run test:screens`: home-desktop, home-tv-hd |
| WEB-016 | Featured hero | label and icon come from the open-item helper for the title | web/src/pages/HomePage.tsx:272,316 | none | web | todo |  |
| WEB-017 | Featured hero | shown only for discs that have menus | web/src/pages/HomePage.tsx:317 | none | module WittyDisc | todo |  |
| WEB-018 | Featured hero | one link | web/src/pages/HomePage.tsx:318 | none | web | todo |  |
| WEB-019 | Hub row | shown only when a row names a library | web/src/pages/HomePage.tsx:215 | none | web | todo |  |
| WEB-020 | Hub row | card per title or show; wide cards for photos, channels and music videos libraries | web/src/pages/HomePage.tsx:207-223 | none | web | partial | WMS#1100 web `npm run test:screens`: card-styles, card-styles-tv-4k, banners, backdrops-iphone |
| WEB-021 | Your libraries tiles | one tile per library in the main menus (hidden on TV, where Libraries is its own tab) | web/src/pages/HomePage.tsx:230-253 | none | web | todo |  |
| WEB-022 | Your libraries | admins only | web/src/pages/HomePage.tsx:236 | none | web | todo |  |
| WEB-023 | Your libraries | admins only | web/src/pages/HomePage.tsx:244-249 | none | web | todo |  |
| WEB-024 | Can’t decide? shuffle | shows a title, its year, runtime and genres | web/src/pages/HomePage.tsx:255-280 | none | web | todo |  |
| WEB-025 | Can’t decide? shuffle | label from the open-item helper | web/src/pages/HomePage.tsx:272 | none | web | todo |  |
| WEB-026 | Can’t decide? shuffle | one link | web/src/pages/HomePage.tsx:273 | none | web | todo |  |
| WEB-027 | Can’t decide? shuffle | one button | web/src/pages/HomePage.tsx:274 | none | web | todo |  |
| WEB-028 | `GET /library/:id` (library page) | music, audiobooks, podcasts: audio library page; photos: WittyPhotos page, or “missing module” notice; shorts: creator shorts library; channels and music videos: creator channels library; radio: radio library; games on a gaming PC (console rig): WittyRigs notice; games: WittyPlay notice; any other kind: video library; unknown id: “Library not found” with Manage libraries link | web/src/pages/LibraryPage.tsx:19-36 | none | web | partial | WMS#1100 web `npm run test:screens`: library-films-desktop, library-books-phone, library-books-tv, library-music, library-photos-grid, library-games-as-carts, library-empty, module-not-installed |
| WEB-029 | `GET /item/:id` (title page, item) | book: redirects to the reader `/read/:id`; photos library: redirects to `/library/:id?view=`; shorts library: `/library/:id?v=`; channels and music videos: `/watch/:id`; radio: `/radio/:id`; game on a gaming PC: `/rigs/game/:id`; game: `/game/:id`; CD image: `/cd/:id`; song, chapter or episode: its album page; | web/src/pages/ItemPage.tsx:49-69 | none | web | partial | WMS#1100 web `npm run test:screens`: detail-film-credits, detail-film-phone, detail-film-tv, detail-film-kids, detail-episode-tv |
| WEB-030 | Item page | “This title” load error with Try again; other errors show “This title isn’t available” with Back to home | web/src/pages/ItemPage.tsx:49-55 | none | web | partial | WMS#1100 web `npm run test:screens`: detail-missing (no layout: the page refuses it) |
| WEB-031 | Item page | phone: one main button; desktop: one button; resumes at saved time | web/src/pages/ItemPage.tsx:144,174-176 | none | web | todo |  |
| WEB-032 | Item page | desktop button; phone puts it behind the More sheet | web/src/pages/ItemPage.tsx:88,177 | none | web | todo |  |
| WEB-033 | Item page | desktop button; phone via More sheet | web/src/pages/ItemPage.tsx:89,178 | none | web | todo |  |
| WEB-034 | Item page | shown when the signed-in person may use Play On (remote allowed); phone via More sheet | web/src/pages/ItemPage.tsx:85,90,179 | none | web | todo |  |
| WEB-035 | Item page | shown when the person may start watch parties; phone via More sheet | web/src/pages/ItemPage.tsx:91,180 | none | web | todo |  |
| WEB-036 | Item page | shown on desktop and phone | web/src/pages/ItemPage.tsx:147,181 | none | web | todo |  |
| WEB-037 | Item page | sheet lists the rows that don’t fit beside the main action | web/src/pages/ItemPage.tsx:99,216-220 | none | web | todo |  |
| WEB-038 | Item page | admins only; desktop button, icon button or in More sheet | web/src/pages/ItemPage.tsx:94,164,182,229 | none | web | todo |  |
| WEB-039 | Item page | admins only; desktop, icon or More sheet | web/src/pages/ItemPage.tsx:95,165,183,230 | none | web | todo |  |
| WEB-040 | Item page | admins only; desktop, icon or More sheet | web/src/pages/ItemPage.tsx:96,166,184,228 | none | web | todo |  |
| WEB-041 | Item page | admins only; shown for discs or titles not in a show; desktop, icon or More sheet | web/src/pages/ItemPage.tsx:97,167,185,231 | none | web | todo |  |
| WEB-042 | Item page | admins only | web/src/pages/ItemPage.tsx:112 | none | web | todo |  |
| WEB-043 | Item page | opens the edit dialog at that section; the parameter is removed afterwards | web/src/pages/ItemPage.tsx:37,52 | none | web | todo |  |
| WEB-044 | Item page | library link; show link; season link (Specials for season 0); episode label | web/src/pages/ItemPage.tsx:117-126 | none | web | todo |  |
| WEB-045 | Item page | one link per genre (first four) | web/src/pages/ItemPage.tsx:134 | none | web | todo |  |
| WEB-046 | Item page | start mode from the disc setting (menu or main feature); tray effect when on; disabled for an encrypted disc | web/src/pages/ItemPage.tsx:70-78,138,152 | none | module WittyDisc | todo |  |
| WEB-047 | Item page (disc) | resume uses the disc title saved; disabled for encrypted disc | web/src/pages/ItemPage.tsx:81-83,156-158 | none | module WittyDisc | todo |  |
| WEB-048 | Item page (disc) | shown only when the disc has menus | web/src/pages/ItemPage.tsx:84,159 | none | module WittyDisc | todo |  |
| WEB-049 | Item page (disc) | disabled for encrypted disc | web/src/pages/ItemPage.tsx:85,160 | none | module WittyDisc | todo |  |
| WEB-050 | Item page (disc, admin) | admins only; entries come from the disc module’s item menu | web/src/pages/ItemPage.tsx:46,86,163,232 | none | module WittyDisc | todo |  |
| WEB-051 | Item page (disc) | message depends on start mode and tray effect | web/src/pages/ItemPage.tsx:76-78,170 | none | module WittyDisc | todo |  |
| WEB-052 | Item page | show or library target | web/src/pages/ItemPage.tsx:210-212 | none | web | todo |  |
| WEB-053 | Item page | shown per metadata provider of the title; the TMDB line is shown on TMDB-sourced titles | web/src/pages/ItemPage.tsx:189-197 | none | web | todo |  |
| WEB-054 | Item page | disc titles show a disc source (image or folder); file path row for admins only | web/src/pages/ItemPage.tsx:199-206 | none | web | todo |  |
| WEB-055 | Item page | shown for titles not in a show | web/src/pages/ItemPage.tsx:209 | none | web | todo |  |
| WEB-056 | Item page | phone only | web/src/pages/ItemPage.tsx:88 | none | web | todo |  |
| WEB-057 | `GET /show/:id` (show page) | desktop and phone layouts; a gone show shows “This show isn’t available” with Back to home; other errors show their message | web/src/pages/ShowPage.tsx:28-51 | none | web | partial | WMS#1100 web `npm run test:screens`: detail-show, detail-show-tv |
| WEB-058 | Show page | shown when a next episode exists; phone and desktop | web/src/pages/ShowPage.tsx:90-99 | none | web | todo |  |
| WEB-059 | Show page | phone and desktop | web/src/pages/ShowPage.tsx:93,101 | none | web | todo |  |
| WEB-060 | Show page | Play On (send the next episode and its queue to another device) | phone: icon button; desktop: labelled button; shown when a next episode exists | web/src/pages/ShowPage.tsx:94,102 | web | todo |  |
| WEB-061 | Show page | phone, admins only | web/src/pages/ShowPage.tsx:95,108-117 | none | web | todo |  |
| WEB-062 | Show page (admin) | admins only; desktop button or More sheet | web/src/pages/ShowPage.tsx:103,112,157 | none | web | todo |  |
| WEB-063 | Show page (admin) | admins only; desktop button or More sheet | web/src/pages/ShowPage.tsx:104,111,156 | none | web | todo |  |
| WEB-064 | Show page (admin) | admins only; desktop button or More sheet | web/src/pages/ShowPage.tsx:105,113,158 | none | web | todo |  |
| WEB-065 | Show page (admin) | admins only; desktop button or More sheet; opens the FindIntros dialog for the selected season | web/src/pages/ShowPage.tsx:37-38,106,114,159 | none | web | todo |  |
| WEB-066 | Show page (admin) | admins only | web/src/pages/ShowPage.tsx:77 | none | web | todo |  |
| WEB-067 | Show page | Edit from a link with `?edit=` opens the edit dialog at that section; the parameter is removed afterwards | web/src/pages/ShowPage.tsx:35,49 | none | web | todo |  |
| WEB-068 | Show page | shown when the show has a network | web/src/pages/ShowPage.tsx:83 | none | web | todo |  |
| WEB-069 | Show page | one tab per season (specials season 0 listed last among others when present); Other videos tab when some episodes have no season; selected from the `season` address parameter | web/src/pages/ShowPage.tsx:53-55,120-129 | none | web | partial | WMS#1100 web `npm run test:screens`: detail-show-season, detail-show |
| WEB-070 | Show page | cards; playlist (table); the show’s own choice is saved for admins | web/src/pages/ShowPage.tsx:62-67,131-137 | none | web | partial | WMS#1100 web `npm run test:screens`: detail-show-episodes-as-a-list, detail-show-playlist-no-pictures. The choice is saved as Personal view (LAY-228) |
| WEB-071 | Show page | shown only when the show has its own layout | web/src/pages/ShowPage.tsx:137 | none | web | todo |  |
| WEB-072 | Show page | card view | web/src/pages/ShowPage.tsx:191-209 | none | web | partial | WMS#1100 web `npm run test:screens`: detail-show, detail-show-season |
| WEB-073 | Show page | card and playlist views | web/src/pages/ShowPage.tsx:178,204 | none | web | partial | WMS#1100 web `npm run test:screens`: detail-show-episodes-as-a-list, detail-show-playlist-no-pictures |
| WEB-074 | Show page | columns: number, title, aired date, length | web/src/pages/ShowPage.tsx:165-189 | none | web | partial | WMS#1100 web `npm run test:screens`: detail-show-playlist-no-pictures |
| WEB-075 | Show page | one link | web/src/pages/ShowPage.tsx:147 | none | web | todo |  |
| WEB-076 | Show page | per provider of the show | web/src/pages/ShowPage.tsx:148-151 | none | web | todo |  |
| WEB-077 | Show page | shown for the first episode | web/src/pages/ShowPage.tsx:146 | none | web | todo |  |
| WEB-078 | `GET /search` (search page) | with a query: Shows section then Everything else section; without a query: “Find anything on this server” help | web/src/pages/SearchPage.tsx:24-72 | none | web | partial | WMS#1100 web `npm run test:screens`: search-idle, search-recent, search-results |
| WEB-079 | Search | a failed search shows “The search didn’t work” with the message; no matches shows “No results” | web/src/pages/SearchPage.tsx:30-35,51-58,63 | none | web | todo |  |
| WEB-080 | Search | phone-width only; empty text does nothing; moves to `/search?q=` | web/src/pages/SearchPage.tsx:12-22 | none | web | todo |  |
| WEB-081 | Search | phone uses the page box; wider screens use the top bar box | web/src/pages/SearchPage.tsx:37-41 | none | web | todo |  |
| WEB-082 | `GET /you` (You page on phones) | phone-width only; on wider screens it redirects to Settings | web/src/pages/YouPage.tsx:10-13 | none | web | todo |  |
| WEB-083 | `GET /review` (Your year, year in review) | year chooser (one row per year the profile has, when more than one); totals (time watched, titles, days, longest run, biggest day, top day); month-by-month chart; what the year was spent on; top shows, movies and videos (links to their pages), artists, creators, genres; empty state “Nothing yet for …” | web/src/pages/ReviewPage.tsx:18-41; web/src/spec/specs/year.ts:36-58 | none | web | todo |  |
| WEB-084 | Your year | one option per year with history | web/src/pages/ReviewPage.tsx:32; web/src/spec/specs/year.ts:36 | none | web | todo |  |
| WEB-085 | Your year | asks first; the profile’s places in videos and books stay | web/src/pages/ReviewPage.tsx:26-31; web/src/spec/specs/year.ts:57 | none | web | todo |  |
| WEB-086 | Collections dialog (New collection / Edit collection, opened from Collections) | name is required (“Give it a name.”) | web/src/pages/CollectionsPage.tsx:18-70; web/src/spec/specs/smartlist.ts:28-31 | none | web | todo |  |
| WEB-087 | Collections dialog | A list you fill (manual) or Smart playlist; kind is chosen only when creating; Smart playlist adds the rule fields | web/src/pages/CollectionsPage.tsx:22,57-58; web/src/spec/specs/smartlist.ts:32-36 | none | web | todo |  |
| WEB-088 | Collections dialog (smart) | Make it (new) or Save (edit) | web/src/pages/CollectionsPage.tsx:37-46,64 | none | web | todo |  |
| WEB-089 | Collections dialog (smart) | shows the count and up to eight posters | web/src/pages/CollectionsPage.tsx:29-36,66 | none | web | todo |  |
| WEB-090 | Collections dialog (smart) | choices: Movies; TV shows; Anime; Discs; Home videos; Music; Music videos; Audiobooks; Podcasts; Books; Creator videos; Vertical videos; Photos | web/src/spec/specs/smartlist.ts:17,37 | none | web | todo |  |
| WEB-091 | Collections dialog (smart) | free text | web/src/spec/specs/smartlist.ts:39 | none | web | todo |  |
| WEB-092 | Collections dialog (smart) | free text | web/src/spec/specs/smartlist.ts:40 | none | web | todo |  |
| WEB-093 | Collections dialog (smart) | free text | web/src/spec/specs/smartlist.ts:41 | none | web | todo |  |
| WEB-094 | Collections dialog (smart) | number, 1800 to 3000 | web/src/spec/specs/smartlist.ts:42-43 | none | web | todo |  |
| WEB-095 | Collections dialog (smart) | number 0 to 10, step 0.5 | web/src/spec/specs/smartlist.ts:44 | none | web | todo |  |
| WEB-096 | Collections dialog (smart) | number from 0 | web/src/spec/specs/smartlist.ts:45 | none | web | todo |  |
| WEB-097 | Collections dialog (smart) | Either (default); Not watched; Started; Watched | web/src/spec/specs/smartlist.ts:18,46 | none | web | todo |  |
| WEB-098 | Collections dialog (smart) | Date added (default); Title; Year; Rating; Length (runtime) | web/src/spec/specs/smartlist.ts:19,47 | none | web | todo |  |
| WEB-099 | Collections dialog (smart) | Highest or newest first (default); Lowest or oldest first | web/src/spec/specs/smartlist.ts:20,48 | none | web | todo |  |
| WEB-100 | Collections dialog (smart) | number 1 to 500, default 100 | web/src/spec/specs/smartlist.ts:49 | none | web | todo |  |
| WEB-101 | Collections dialog (smart) | on or off | web/src/spec/specs/smartlist.ts:50 | none | web | todo |  |
| WEB-102 | Collections dialog (smart) | on or off | web/src/spec/specs/smartlist.ts:51 | none | web | todo |  |
| WEB-103 | Collections dialog | shown when the collection is not a built-in one; each profile sees what its own limits allow | web/src/spec/specs/smartlist.ts:57 | none | web | todo |  |
| WEB-104 | Collections dialog | closes without saving | web/src/pages/CollectionsPage.tsx:64 | none | web | todo |  |
| WEB-105 | `GET /` sign-in screen when no one is signed in (AuthPage) | “Who’s watching?” profile tiles when the server asks for profile style (shows each profile’s avatar, name, and a Kids or Guest tag; the username under the name on TV when they differ); classic name and password form when the server uses classic style or there are no profiles | web/src/pages/AuthPage.tsx:25-93 | none | web | done | crates/wms-http/tests/flows.rs: whos_watching; checked in the browser (web/src/app/SignIn.tsx, Choose.tsx) |
| WEB-106 | Sign-in | a profile with a password opens the password form for it; a profile with no password (Kids and Guest) signs in with one tap; a parents’ PIN is asked on a device a kids’ profile is kept on | web/src/pages/AuthPage.tsx:31-41,69 | none | web | done | crates/wms-http/tests/flows.rs: switching_profile; checked in the browser (web/src/app/Choose.tsx, Switch.tsx) |
| WEB-107 | Sign-in | opens the classic name and password form | web/src/pages/AuthPage.tsx:80 | none | web | todo |  |
| WEB-108 | Sign-in | shown on the profile screen and the password form | web/src/pages/AuthPage.tsx:58,81,90,47-48,56 | none | web | todo |  |
| WEB-109 | Sign-in | shown only in the native shell | web/src/pages/AuthPage.tsx:59,82,55 | none | web | todo |  |
| WEB-110 | Sign-in footer links | on both sign-in screens | web/src/pages/AuthPage.tsx:60 | none | web | todo |  |
| WEB-111 | Sign-in form | Enter submits; a wrong password on a chosen profile says “That password isn’t right. Try again.”; other failures show the server’s message or “Sign-in failed”; the Back action returns to the profile screen when profiles are shown | web/src/pages/AuthPage.tsx:95-146 | none | web | todo |  |
| WEB-112 | Sign-in form | code field and a Back action to return to the password step; a wrong code keeps the step open | web/src/pages/AuthPage.tsx:103-124,132-140 | none | web | todo |  |
| WEB-113 | `GET /pair` (Sign in a TV or another device with a code; PairPage) | code from the address (QR) fills in and is looked up at once; otherwise typed; Continue looks it up (`POST /api/pair/info`) | web/src/pages/PairPage.tsx:24-56,124-127 | none | web | todo |  |
| WEB-114 | `/pair` (approve a sign-in) | choices: the signed-in person, or other non-administrator profiles (the Choose-who list comes from `GET /api/users`) | web/src/pages/PairPage.tsx:98-102,133 | none | web | todo |  |
| WEB-115 | `/pair` (approve) | shown when the TV asks for a PIN; exactly the PIN length; wrong PIN keeps the question open with the tries left; too many wrong PINs ends the sign-in (“Start again on the TV.”) | web/src/pages/PairPage.tsx:58,62,65,75-82 | none | web | todo |  |
| WEB-116 | `/pair` (approve as an administrator) | shown when the administrator signs a device in as themselves; wrong password keeps the question open | web/src/pages/PairPage.tsx:35-38,59,62,71-74,137 | none | web | todo |  |
| WEB-117 | `/pair` (approve) | signs the device in; done screen names the device and profile | web/src/pages/PairPage.tsx:64-68,139 | none | web | todo |  |
| WEB-118 | `/pair` (approve) | ends the request; done screen says it was denied | web/src/pages/PairPage.tsx:90-93,126,139 | none | web | todo |  |
| WEB-119 | `/pair` (signed-in person) | the code counts down (expires after a set time, shown as a clock); names the profile it signs in as; administrators re-type their password first | web/src/pages/PairPage.tsx:96-117,128,147 | none | web | todo |  |
| WEB-120 | `/pair` | message beside the get-code button | web/src/pages/PairPage.tsx:110,114-115 | none | web | todo |  |
| WEB-121 | `/pair` for a kids or guest profile (not an administrator, not adult) | shows “adults only” screen instead of the pairing page | web/src/pages/PairPage.tsx:138 | none | web | todo |  |
| WEB-122 | `/pair` | one link | web/src/pages/PairPage.tsx:155 | none | web | todo |  |
| WEB-123 | Sign-in and pairing forms | on the sign-in form and the pairing form | web/src/pages/AuthPage.tsx:142; web/src/pages/PairPage.tsx:120 | none | web | todo |  |
| WEB-124 | `GET /away` (Connect a device, from away) | signed in: the Connect a device page (same content as Settings, Remote Access); signed out: a standalone page with three steps (Sign in; open Connect a device and choose Show a code; on the new device add a server and enter the code or scan the QR code) and a Sign in button | web/src/pages/AwayPage.tsx:15-33 | none | web | todo |  |
| WEB-125 | `GET /s/:token` (shared link, public, no account) | photos set: a grid of tiles (each opens the viewer); a single shared item opens at once; kind item or photos; the title and expiry date shown on the page | web/src/pages/SharedPage.tsx:21-74 | none | web | todo |  |
| WEB-126 | Shared link | “This link has ended, or it was never valid.” | web/src/pages/SharedPage.tsx:32,34 | none | web | todo |  |
| WEB-127 | Shared link | click a tile; viewer shows the image at full size (1920 wide) or a video with its own controls | web/src/pages/SharedPage.tsx:45,52-60,76-81 | none | web | todo |  |
| WEB-128 | Shared link viewer | shown when there is one in that direction | web/src/pages/SharedPage.tsx:55-56,61-62 | none | web | todo |  |
| WEB-129 | Shared link viewer | one button | web/src/pages/SharedPage.tsx:57,65 | none | web | todo |  |
| WEB-130 | Shared link viewer | shown only when the link allows download; link to `/api/share/:token/original/:id` | web/src/pages/SharedPage.tsx:67 | none | web | todo |  |
| WEB-131 | Shared link viewer | video items only | web/src/pages/SharedPage.tsx:79-81 | none | web | todo |  |
| WEB-132 | `/setup` first-time setup (SetupWizard) | steps listed in the wizard: Welcome; Language (locale, advanced only); Account; Storage (where data is kept); Server name; People; Modules; Media; Games (module step); Live TV (module step); Discs; Details; Logos; Music; Karaoke; Listings; Look; Colours; TV guide; Network; Remote; Done | web/src/pages/SetupWizard.tsx:37-183; web/src/pages/setup/plan.ts | none | web | todo |  |
| WEB-133 | Setup wizard | only when signed in and the step is done; Welcome and Account are not links | web/src/pages/SetupWizard.tsx:124-138 | none | web | todo |  |
| WEB-134 | Setup wizard | progress is saved to the server as the person moves (`PUT /api/setup/state`) so a reload or another browser carries on | web/src/pages/SetupWizard.tsx:75-76 | none | web | todo |  |
| WEB-135 | Setup wizard | “Skip for now” button, and the step is set up later in Settings | web/src/pages/SetupWizard.tsx:195-200 | none | web | todo |  |
| WEB-136 | Setup wizard | module-owned steps for Games and Live TV | web/src/pages/SetupWizard.tsx:91-97,162-163 | none | module WittyTuner; module WittyPlay | todo |  |
| WEB-137 | Setup wizard | at the Done step; the admin only; retried on next visit if the save fails | web/src/pages/SetupWizard.tsx:98-106,175 | none | web | todo |  |
| WEB-138 | Setup wizard | creates the first account | web/src/pages/SetupWizard.tsx:144-156 | none | web | todo |  |
| WEB-139 | Setup wizard | basic goes to Account; advanced goes to Language first and shows the extra steps (Locale, Logos, Details, Music, Karaoke, Listings, Look, TV guide, Network, Remote) | web/src/pages/SetupWizard.tsx:142,143 | none | web | todo |  |
| WEB-140 | Setup wizard | opens the Getting started guide in a new tab | web/src/pages/SetupWizard.tsx:117 | none | web | todo |  |
| WEB-141 | Audiobook, podcast and (fallback) music library page | tab set depends on kind: podcasts = Home and Podcasts; audiobooks = Home, Books, Authors; music = Home, Albums, Artists, Songs, Playlists (plus Music videos); the tab sets the address `?tab=` | web/src/pages/AudioLibrary.tsx:29-79 | none | web | todo |  |
| WEB-142 | Audio library | shown in the library header | web/src/pages/AudioLibrary.tsx:65; web/src/components/common.tsx:50 | none | web | todo |  |
| WEB-143 | Audio library (podcasts, admin) | administrators only | web/src/pages/AudioLibrary.tsx:66,69 | none | web | todo |  |
| WEB-144 | Audio library | albums (not podcasts): Title; Artist (Author for books); Year (newest first); Recently added (newest first); Most played (newest first); artists: Name; Most albums (Most books) newest-first; songs (all songs or liked): Title; Artist; Album; Year (newest first); Date added (newest first); Length (longest first); other songs views keep the server order; direction: ascending or descending (`?desc=1`) | web/src/pages/AudioLibrary.tsx:40-62 | none | web | todo |  |
| WEB-145 | Audio library | click the hero title opens its album page; Play my music (random 500 songs, music only); Play this album / Play this book / Play this show (starts the album; a book starts at its first unfinished chapter) | web/src/pages/AudioLibrary.tsx:81-143 | none | web | todo |  |
| WEB-146 | Audio library Home | each entry shows art, album, artist, percent listened and a Resume button (plays the album from that song) | web/src/pages/AudioLibrary.tsx:146-165 | none | web | todo |  |
| WEB-147 | Audio library Home | artist tiles open the artist page; round See-all tile to the Artists tab | web/src/pages/AudioLibrary.tsx:168-175 | none | web | todo |  |
| WEB-148 | Audio library Home | album or book tiles; See all to the Albums tab | web/src/pages/AudioLibrary.tsx:176-181 | none | web | todo |  |
| WEB-149 | Audio library Home | each row plays from that song; See all to Songs tab | web/src/pages/AudioLibrary.tsx:182-188 | none | web | todo |  |
| WEB-150 | Audio library Home | Music videos shelf (music library with a music video library) | web/src/pages/AudioLibrary.tsx:189 | none | web | todo |  |
| WEB-151 | Audio library Home | Played lately shelf (music only) with See all | web/src/pages/AudioLibrary.tsx:190-196 | none | web | todo |  |
| WEB-152 | Audio library Home | podcasts: “Your podcasts will live here” with podcast ways and, for admins, the podcast finder; other kinds: LibraryEmpty with a scan prompt for administrators | web/src/pages/AudioLibrary.tsx:98-108 | none | web | todo |  |
| WEB-153 | Audio library | genre select only when genres exist; artist chip clears the artist filter; empty states for genre (Nothing in this genre) and podcasts (finder) | web/src/pages/AudioLibrary.tsx:201-245 | none | web | todo |  |
| WEB-154 | Audio library Artists tab | free text; Find an author for books; sort by albums ascending by count; reverse with direction | web/src/pages/AudioLibrary.tsx:248-269 | none | web | todo |  |
| WEB-155 | Audio library Songs tab | the view sets the list (`?view=`); sort and direction apply only to All songs and Liked | web/src/pages/AudioLibrary.tsx:272,301-303 | none | web | todo |  |
| WEB-156 | Audio library Songs tab | Play starts at the first; Shuffle plays a shuffled copy; both disabled when empty | web/src/pages/AudioLibrary.tsx:306-307 | none | web | todo |  |
| WEB-157 | Audio library Songs tab | free text on title; Genre select | web/src/pages/AudioLibrary.tsx:279-285,309-315 | none | web | todo |  |
| WEB-158 | Audio library Songs tab | hearts on music, not on podcast episodes; empty states “Nothing matches that”, “No liked songs yet”, “Nothing played yet”, “No songs here” | web/src/pages/AudioLibrary.tsx:317-319,366-392 | none | web | todo |  |
| WEB-159 | Audio library track rows | see music row menu entries (pages/music/parts.tsx) | web/src/pages/AudioLibrary.tsx:388 | none | web | todo |  |
| WEB-160 | Audio library Playlists tab | four built-in lists; Shuffle not offered here | web/src/pages/AudioLibrary.tsx:324-349 | none | web | todo |  |
| WEB-161 | Audio library Playlists tab | user lists only (system lists hidden); empty state explains the Add to playlist menu and smart playlists | web/src/pages/AudioLibrary.tsx:351-361 | none | web | todo |  |
| WEB-162 | Album or book page (AlbumPage, `/album/:lib?artist=&album=`) | Play or Continue (books resume at the first unfinished chapter; podcasts show Play newest) | web/src/pages/AudioLibrary.tsx:404-471 | none | web | partial | WMS#1100 web `npm run test:screens`: detail-album, detail-album-two-discs-tv |
| WEB-163 | Album page | one link per disc still present | web/src/pages/AudioLibrary.tsx:437,472 | none | module WittyCD | done | replaced: a CD is one item of kind cd (its sheet and files, LIB-022) that opens in WittyCD's player, so there are no CD tracks on an album page to link from and no link to a disc whose image is gone (the scan no longer finds it); wittycd scan_host::a_sheet_and_its_image_are_one_disc_that_plays; wittycd tests::api::the_disc_for_a_player (404 for an item that isn't a disc) |
| WEB-164 | Album page | Shuffle (music) | web/src/pages/AudioLibrary.tsx:473 | none | web | todo |  |
| WEB-165 | Album page | Station (start a radio from the first track) (music) | web/src/pages/AudioLibrary.tsx:474 | none | web | todo |  |
| WEB-166 | Album page | queues all tracks; toast confirms | web/src/pages/AudioLibrary.tsx:475-476 | none | web | todo |  |
| WEB-167 | Album page | Play on… (send the album to another device) | web/src/pages/AudioLibrary.tsx:477 | none | web | todo |  |
| WEB-168 | Album page | Like all / Unlike all (heart toggles every track) (music) | web/src/pages/AudioLibrary.tsx:478 | none | web | todo |  |
| WEB-169 | Album page (admin) | administrators only | web/src/pages/AudioLibrary.tsx:479,490 | none | web | todo |  |
| WEB-170 | Album page | podcasts show episodes with download | web/src/pages/AudioLibrary.tsx:448-451,485-486 | none | web | todo |  |
| WEB-171 | Album page | administrators on podcast shows | web/src/pages/AudioLibrary.tsx:482 | none | web | todo |  |
| WEB-172 | Album page | versions share the base title; other albums of the same artist | web/src/pages/AudioLibrary.tsx:452-456,487-488 | none | web | todo |  |
| WEB-173 | Album page | Back link to the library | web/src/pages/AudioLibrary.tsx:462 | none | web | todo |  |
| WEB-174 | Podcasts | results show artwork, title, author and genre; Follow per result (“Following” once added) | web/src/pages/Podcasts.tsx:20-42,65-79 | none | web | todo |  |
| WEB-175 | Podcasts | pasting a web address into the search box switches to this tab and fills it in | web/src/pages/Podcasts.tsx:21-62 | none | web | todo |  |
| WEB-176 | Podcasts | shows “Following”; the dialog stays open for more | web/src/pages/Podcasts.tsx:35-41 | none | web | todo |  |
| WEB-177 | Podcasts | Done closes it | web/src/pages/Podcasts.tsx:96-102 | none | web | todo |  |
| WEB-178 | Podcasts | toast “Checked for new episodes” | web/src/pages/Podcasts.tsx:113,121 | none | web | todo |  |
| WEB-179 | Podcasts | Off (0); keep 1; 3; 5; 10; 25 newest episodes; the current choice marked (administrators) | web/src/pages/Podcasts.tsx:114,123; web/src/spec/specs/podcastAdmin.ts:9-15 | none | web | todo |  |
| WEB-180 | Podcasts | asks first (“Stop following …?”, downloaded episodes stay); returns to the previous page (administrators) | web/src/pages/Podcasts.tsx:115-122 | none | web | todo |  |
| WEB-181 | Podcasts | administrators only; shown on episodes that stream from the web; shows “saved” when already on the server; Saving… while working | web/src/pages/Podcasts.tsx:128-140 | none | web | todo |  |
| WEB-182 | Podcasts | shown on an empty podcasts library and when adding one | web/src/pages/Podcasts.tsx:86-94 | none | web | todo |  |
| WEB-183 | Radio library page (`/library/:id` for a radio library) | favourites row; recently played row (12); all stations grid; off-air stations sorted to the end; a note when stations are off the air | web/src/pages/RadioLibrary.tsx:83-168 | none | web | todo |  |
| WEB-184 | Radio library | free text | web/src/pages/RadioLibrary.tsx:139,113-114 | none | web | todo |  |
| WEB-185 | Radio library | choose a genre or country; choosing again clears it; the filter bar is a spec page | web/src/pages/RadioLibrary.tsx:89-90,100-112,156-157 | none | web | todo |  |
| WEB-186 | Radio library | plays the list the card is in | web/src/pages/RadioLibrary.tsx:47-58,75-77 | none | web | todo |  |
| WEB-187 | Radio library | card title and art link to `/radio/:id` | web/src/pages/RadioLibrary.tsx:65 | none | web | todo |  |
| WEB-188 | Radio library (admin) | shown when the library has stations; administrators only | web/src/pages/RadioLibrary.tsx:127-141 | none | web | todo |  |
| WEB-189 | Radio library (admin) | administrators only; also on the empty state | web/src/pages/RadioLibrary.tsx:142,150,166 | none | web | todo |  |
| WEB-190 | Radio library | empty state “No stations yet” (guidance differs for administrators and others); failed load with Try again | web/src/pages/RadioLibrary.tsx:145-151 | none | web | todo |  |
| WEB-191 | Radio library | “No stations match” with a clear-filters button | web/src/pages/RadioLibrary.tsx:162 | none | web | todo |  |
| WEB-192 | Add stations dialog | Search (the free community directory); Stream address; Playlist | web/src/pages/RadioLibrary.tsx:175-188 | none | web | todo |  |
| WEB-193 | Add stations > Search | filters: Genre, Country, Language (each “Any” or a value from the directory’s lists); results show logo, tags, country and quality (codec and bitrate); empty result text; Show more pages 30 at a time | web/src/pages/RadioLibrary.tsx:191-239,242-262,286 | none | web | todo |  |
| WEB-194 | Add stations > Search | Add a station (`POST /api/radio/directory/add`), per result; shows Added | web/src/pages/RadioLibrary.tsx:232-238,279-281 | none | web | todo |  |
| WEB-195 | Add stations > Search | Try again after a failed search | web/src/pages/RadioLibrary.tsx:263 | none | web | todo |  |
| WEB-196 | Add stations > Stream address | name up to 200 characters, genre up to 80 | web/src/pages/RadioLibrary.tsx:295-311 | none | web | todo |  |
| WEB-197 | Add stations > Playlist | choose a playlist file or paste the text; “No stations were found in that playlist.” when none; “N stations added” | web/src/pages/RadioLibrary.tsx:314-334 | none | web | todo |  |
| WEB-198 | Add stations dialog | closes and refreshes the list | web/src/pages/RadioLibrary.tsx:178 | none | web | todo |  |
| WEB-199 | Station page (`GET /radio/:id`) | one button; the station keeps playing in the player | web/src/pages/RadioLibrary.tsx:343-400 | none | web | todo |  |
| WEB-200 | Station page | on or off | web/src/pages/RadioLibrary.tsx:368-371,394 | none | web | todo |  |
| WEB-201 | Station page | Play on… (send the station to another device) | web/src/pages/RadioLibrary.tsx:395 | none | web | todo |  |
| WEB-202 | Station page | Website link (only for a safe address) | web/src/pages/RadioLibrary.tsx:396 | none | web | todo |  |
| WEB-203 | Station page | now-playing line while this station plays | web/src/pages/RadioLibrary.tsx:398,423-427 | none | web | todo |  |
| WEB-204 | Station page | off-air and trouble notices (with the last time it answered) | web/src/pages/RadioLibrary.tsx:401-404 | none | web | todo |  |
| WEB-205 | Station page | genre chips linking to the library filtered by genre | web/src/pages/RadioLibrary.tsx:406-410 | none | web | todo |  |
| WEB-206 | Station page (admin) | reports “The station answered” or the reason it did not | web/src/pages/RadioLibrary.tsx:372-375,413 | none | web | todo |  |
| WEB-207 | Station page (admin) | shown when the station came from the directory; “Details filled in from the directory” | web/src/pages/RadioLibrary.tsx:376,381,413 | none | web | todo |  |
| WEB-208 | Station page (admin) | asks first (“Remove …?”); returns to the library | web/src/pages/RadioLibrary.tsx:377-380,413 | none | web | todo |  |
| WEB-209 | Station page | up to 12 stations sharing a genre | web/src/pages/RadioLibrary.tsx:359,416 | none | web | todo |  |
| WEB-210 | Station page | Back link to the library | web/src/pages/RadioLibrary.tsx:386 | none | web | todo |  |
| WEB-211 | Station page | “This station can’t be found” with Go home | web/src/pages/RadioLibrary.tsx:362 | none | web | todo |  |
| WEB-212 | `GET /fix-matches` (Fix matches, administrators only) | non-administrators see “This page is for administrators” | web/src/pages/FixMatches.tsx:32-54,38 | none | web | todo |  |
| WEB-213 | Fix matches | address `?page=` | web/src/pages/FixMatches.tsx:43,35 | none | web | todo |  |
| WEB-214 | Fix matches | address `?library=` | web/src/pages/FixMatches.tsx:37,46-47 | none | web | todo |  |
| WEB-215 | Fix matches review | Needs a look (default); No match; Not sure; Looks right; You chose; Left alone; Everything; Removed (titles taken out of a library); address `?tab=`; counts per tab | web/src/pages/FixMatches.tsx:28,56-74,163 | none | web | todo |  |
| WEB-216 | Fix matches review | search the list by title (`?search=`, free text) | web/src/pages/FixMatches.tsx:61,72,171 | none | web | todo |  |
| WEB-217 | Fix matches review | resumes on reopen; “They all have suggestions already” when none needed | web/src/pages/FixMatches.tsx:63,77-87,168-169 | none | web | todo |  |
| WEB-218 | Fix matches review | Choose all sure ones (every title with a top suggestion at score 90 or more, ticked for a group action) | web/src/pages/FixMatches.tsx:158,170 | none | web | todo |  |
| WEB-219 | Fix matches review | state words: No match; Not sure; Looks right; You chose this; Left alone | web/src/pages/FixMatches.tsx:176-204 | none | web | todo |  |
| WEB-220 | Fix matches review | detail opens for the highlighted title | web/src/pages/FixMatches.tsx:205,233-308 | none | web | todo |  |
| WEB-221 | Fix matches review | accept the first suggestion, or one of suggestions 1 to 6 | web/src/pages/FixMatches.tsx:97-103,134,141,292 | none | web | todo |  |
| WEB-222 | Fix matches review | “left with no match” or “kept as it is” depending on the title’s state | web/src/pages/FixMatches.tsx:104-109,136,289 | none | web | todo |  |
| WEB-223 | Fix matches review | free-text query | web/src/pages/FixMatches.tsx:261-263,290,302 | none | web | todo |  |
| WEB-224 | Fix matches review | fields chosen by default from the preview; Back to the results | web/src/pages/FixMatches.tsx:265-272,306 | none | web | todo |  |
| WEB-225 | Fix matches review | applies the picked fields; can be undone from the bar | web/src/pages/FixMatches.tsx:273-279 | none | web | todo |  |
| WEB-226 | Fix matches review | Edit details (opens the edit dialog for the title) | web/src/pages/FixMatches.tsx:226,287 | none | web | todo |  |
| WEB-227 | Fix matches review | Renumber (show episodes; opens the renumber dialog) | for shows; web/src/pages/FixMatches.tsx:228,288 | none | web | todo |  |
| WEB-228 | Fix matches review | shown when any title is ticked | web/src/pages/FixMatches.tsx:211-216,227 | none | web | todo |  |
| WEB-229 | Fix matches review | shown after any accept, leave, match or renumber; also key U | web/src/pages/FixMatches.tsx:92-113,217-219 | none | web | todo |  |
| WEB-230 | Fix matches review | keys are off while typing or with a dialog open | web/src/pages/FixMatches.tsx:118-145,208 | none | web | todo |  |
| WEB-231 | Fix matches review | per removed title; “Nothing has been taken out” when empty | web/src/pages/FixMatches.tsx:311-327 | none | web | todo |  |
| WEB-232 | Fix matches History tab | batch undo per change; “No changes yet” when empty | web/src/pages/FixMatches.tsx:329-345 | none | web | todo |  |
| WEB-233 | Fix matches Naming rules | choose a library first | web/src/pages/FixMatches.tsx:350-358 | none | web | todo |  |
| WEB-234 | Naming rules | new rule with pattern empty, look everywhere, no tags, no bonus, on | web/src/pages/FixMatches.tsx:399 | none | web | todo |  |
| WEB-235 | Naming rules | How the path reads (pattern, e.g. Folder/{year} - {title}); Where to look (Look everywhere; Don’t look it up; TMDB only; TVmaze only; TheTVDB only; Wikidata only; AniList only); Add tags (comma-separated); These are bonus features (No; trailer; featurette; behind the scenes; deleted scene; interview; short; other); On (switch) | web/src/pages/FixMatches.tsx:370-392 | none | web | todo |  |
| WEB-236 | Naming rules | Remove the rule (icon button per rule) | web/src/pages/FixMatches.tsx:393 | none | web | todo |  |
| WEB-237 | Naming rules | lists the first 50 files that would match and what each would become; changes nothing | web/src/pages/FixMatches.tsx:364-367,400,403-411 | none | web | todo |  |
| WEB-238 | Naming rules | applies to new and changed files on the next scan; disabled until something changed or while a pattern is empty | web/src/pages/FixMatches.tsx:360-363,401 | none | web | todo |  |
| WEB-239 | Fix matches | season filter (all or one season); shift by a number; rows give each episode’s season and episode number; save (`GET /api/meta/show/:id/episodes`, then the renumber save) | web/src/pages/FixMatches.tsx:422-437 | none | web | todo |  |
| WEB-240 | Fix matches | Bulk edit dialog for ticked titles | web/src/pages/FixMatches.tsx:227 | none | web | todo |  |
| WEB-241 | `GET /settings/users` (Settings, Users; also Name and logo, Profiles and parental limits in the settings menu) | Your account panel for everyone; the profile list shows only for administrators and adults (kids and guests see none); the administrator sees everyone, adults see their Kids profiles | web/src/pages/Profiles.tsx:33-115 | none | web | todo |  |
| WEB-242 | Your account | shown to adults and administrators; kids and guests see “managed by the adults” text; other devices are signed out | web/src/pages/Profiles.tsx:49,66-70 | none | web | todo |  |
| WEB-243 | Your account | profile name up to 60 characters; username up to 40, must be unique; only when the person may edit their profile | web/src/pages/Profiles.tsx:130-155 | none | web | todo |  |
| WEB-244 | Your account | shown when the person may set a picture; saves at once | web/src/pages/Profiles.tsx:157-159,145-146 | none | web | todo |  |
| WEB-245 | Your account | on or off; saves at once | web/src/pages/Profiles.tsx:160-163,142-144 | none | web | todo |  |
| WEB-246 | Profile list | for profiles other than yourself | web/src/pages/Profiles.tsx:87,195-213 | none | web | todo |  |
| WEB-247 | Profile list | username required | web/src/pages/Profiles.tsx:195-213 | none | web | todo |  |
| WEB-248 | Profile list | opens the password dialog | web/src/pages/Profiles.tsx:88,216-270 | none | web | todo |  |
| WEB-249 | Password dialog | Save (`PUT /api/users/:id/password`); for an administrator’s account, the own current password and authenticator code are asked; the old one stops working and the profile is signed out everywhere | web/src/pages/Profiles.tsx:220-270 | none | web | todo |  |
| WEB-250 | Password dialog | shown for kids and guest profiles that have one; the profile then signs in with a tap on the home network | web/src/pages/Profiles.tsx:242-249,254 | none | web | todo |  |
| WEB-251 | Profile list | for profiles other than administrators | web/src/pages/Profiles.tsx:89,355-474 | none | web | todo |  |
| WEB-252 | Profile list | for profiles other than administrators | web/src/pages/Profiles.tsx:90,109 | none | web | todo |  |
| WEB-253 | Profile list | administrators only | web/src/pages/Profiles.tsx:91,110 | none | web | todo |  |
| WEB-254 | Profile list | asks first; the watch history is deleted too; an administrator’s removal asks for your password and authenticator code (RemoveAdmin) | web/src/pages/Profiles.tsx:50-53,92,168-192 | none | web | todo |  |
| WEB-255 | Profile list | shown when adults or administrators manage profiles; with no profiles and not an administrator: Add a Kids profile | web/src/pages/Profiles.tsx:98,102,104 | none | web | todo |  |
| WEB-256 | Add a profile dialog | administrators choose any; adults add Kids only; the kind sets the other choices | web/src/pages/Profiles.tsx:31,289-319 | none | web | todo |  |
| WEB-257 | Add a profile dialog | Username; Profile name (optional); Password (required for an adult, at least 8 characters; optional PIN or password for kids and guest, at least 4 if used) | web/src/pages/Profiles.tsx:300-334 | none | web | todo |  |
| WEB-258 | Add a profile dialog | adult profiles, when an administrator adds one; asks for the own password and code | web/src/pages/Profiles.tsx:294,331,332 | none | web | todo |  |
| WEB-259 | Add a profile dialog | kids default 7; guest default 13; shown for kids and guests | web/src/pages/Profiles.tsx:22-28,340-351,333 | none | web | todo |  |
| WEB-260 | Add a profile dialog | disabled until the username is entered and the password rule is met | web/src/pages/Profiles.tsx:302-315 | none | web | todo |  |
| WEB-261 | Limits dialog tab | age level (Little kids; Kids 7+; Older kids 10+; Teens 13+; Older teens 16+; Everything); also show titles without a rating (when an age is set); a different age for some kinds; Libraries (none ticked means all); Hide genres; Exceptions (always allow / never allow particular titles or shows, search); Show only these genres; Collections (allow or hide a collection); tag rules | web/src/pages/Profiles.tsx:424-470 | none | web | partial | Age limit, music's own age, libraries and genres are in the dialog; the other kinds' ages, always/never titles and collections aren't yet (checked in the browser: People → Limits saved as typed (GET /accounts/{id}/limits), the server's refusal shown, fits 320 px) |
| WEB-262 | Limits dialog tab | feature switches (per kind, from the feature list); Live TV on or off; channels made from libraries; antenna, cable and IPTV channels (both only when Live TV is on); ask for the parents’ PIN to leave this profile (kids and guest; only once a PIN is set); remove the password (kids and guest with one) | web/src/pages/Profiles.tsx:409-423 | none | web | done | checked in the browser: People → Limits saved as typed (GET /accounts/{id}/limits), the server's refusal shown, fits 320 px (features, channels, kept on its devices) |
| WEB-263 | Limits dialog tab | see Screen time rows in settings (pages/settings/ParentalControls.tsx) | web/src/pages/Profiles.tsx:408 | none | web | done | checked in the browser: People → Limits saved as typed (GET /accounts/{id}/limits), the server's refusal shown, fits 320 px (screen time: minutes, earliest time, both bedtimes) |
| WEB-264 | Limits dialog | Save limits (`PUT /api/users/:id/access`) and Cancel | web/src/pages/Profiles.tsx:396-397,404 | none | web | done | checked in the browser: People → Limits saved as typed (GET /accounts/{id}/limits), the server's refusal shown, fits 320 px |
| WEB-265 | `GET /settings/logs` (WittyLog page, the tabs above its content) | `?tab=` picks the tab; `?session=` and `?module=` open the Viewer on that session or module | web/src/pages/LogSettings.tsx:26-53,100-111 | none | web | done | web/src/app/settings/logs/Logs.tsx; checked in headless Chromium at 1100 and 375 px against a fresh server: tabs, `?tab=`, `?session=`, `?module=`, `?kind=` |
| WEB-266 | WittyLog | shows the error with Try again | web/src/pages/LogSettings.tsx:55-58,81 | none | web | partial | web/src/app/settings/logs/Logs.tsx shows LoadFailed with Try again; the failure was not provoked in the browser |
| WEB-267 | WittyLog | shown when the log can’t be written to its folder (kept in memory and on the console, retried every 30 seconds), when the disk is nearly full (only warnings and errors kept, old logs removed), when lines were lost, or when lines were left out because the disk could not keep up | web/src/pages/LogSettings.tsx:35-43,83 | none | web | partial | web/src/app/settings/logs/Logs.tsx shows all four states; wms-log writer disk_tests::a_nearly_full_disk_is_noticed_and_counted; the banner was not provoked in the browser |
| WEB-268 | WittyLog | shown while a recording runs (its end time shown) | web/src/pages/LogSettings.tsx:84,98 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: the recording banner and its end time |
| WEB-269 | WittyLog | a toast confirms the save; shows Saving while working | web/src/pages/LogSettings.tsx:85-94,98 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: every change of what to log and the log folder |
| WEB-270 | WittyLog | crash banner for crashes not yet seen (mark as seen, `POST /api/logs/crashes/:id/seen`) | web/src/pages/LogSettings.tsx:69-73,97 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: an unclean stop, the banner, mark as seen |
| WEB-271 | WittyLog Viewer (Settings, WittyLog, Viewer tab) | polls every 2 seconds while visible (retries every 6 seconds after a failure); keeps the newest 1,000 lines; a notice when more lines came than were shown | web/src/pages/settings/logs/Viewer.tsx:17-23,137-227,297-301 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: a new line arrived by polling, no requests while hidden; crates/wms-http/tests/diag.rs the_viewer_is_told_of_more_lines_and_what_a_failure_means (`more`) |
| WEB-272 | WittyLog Viewer | asks the server to search older log files; a busy-search message when another search is running | web/src/pages/settings/logs/Viewer.tsx:229-252 | none | web | partial | checked in headless Chromium at 1100 and 375 px against a fresh server: Search older log files; the server searches one at a time and the busy message was not provoked |
| WEB-273 | WittyLog Viewer filter | address does not hold it | web/src/pages/settings/logs/Viewer.tsx:308-314 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: Errors only |
| WEB-274 | WittyLog Viewer filter | address `?module=` | web/src/pages/settings/logs/Viewer.tsx:316-322,280 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: `?module=` |
| WEB-275 | WittyLog Viewer filter | for a chosen kind, the newest sessions of that kind are listed to follow end to end; audit lines are always recorded whatever the levels say; address `?kind=` | web/src/pages/settings/logs/Viewer.tsx:323-330,281,348-358 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: `?kind=game`, its sessions listed and followed |
| WEB-276 | WittyLog Viewer filter | free text | web/src/pages/settings/logs/Viewer.tsx:331-333,161 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: free text |
| WEB-277 | WittyLog Viewer filter | address `?session=` | web/src/pages/settings/logs/Viewer.tsx:334-337,272-277 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: `?session=` |
| WEB-278 | WittyLog Viewer filter | one chip per area of the server; several may be ticked | web/src/pages/settings/logs/Viewer.tsx:339-346 | none | web | partial | checked in headless Chromium at 1100 and 375 px against a fresh server: the areas list; the server has no per-request mark, see WEB-281 |
| WEB-279 | WittyLog Viewer | Clear filters (shown when any filter is set) | web/src/pages/settings/logs/Viewer.tsx:347,282 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server |
| WEB-280 | WittyLog Viewer | long fields shown in a scrollable block; keyboard Up and Down move line by line | web/src/pages/settings/logs/Viewer.tsx:58-135 | none | web | partial | web/src/app/settings/logs/Viewer.tsx; lines opened in the browser, long fields and arrow keys not tried there |
| WEB-281 | WittyLog Viewer line actions | shown when the line carries a session, request or failed request | web/src/pages/settings/logs/Viewer.tsx:125-130 | none | web | partial | checked in headless Chromium at 1100 and 375 px against a fresh server: session actions; the Rust server writes no request id on its own log lines, so Only this request shows only for lines that carry one (an app report) |
| WEB-282 | WittyLog | records all areas and modules, including the titles of what is played; shows the recording end time | web/src/pages/settings/logs/WhatToLog.tsx:45-59 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: Record everything, the end time, Stop now |
| WEB-283 | WittyLog | on or off | web/src/pages/settings/logs/WhatToLog.tsx:60-63 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: flight recorder switch |
| WEB-284 | WittyLog | on or off | web/src/pages/settings/logs/WhatToLog.tsx:64-66 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: switch |
| WEB-285 | WittyLog | takes effect at once with no restart; changing the client-reporting area also updates the apps’ preferences | web/src/pages/settings/logs/WhatToLog.tsx:12-18,29-40,68-75 | none | web | partial | checked in headless Chromium at 1100 and 375 px against a fresh server: levels take effect at once; the new web app sends no error reports yet, so the client area changes no app preference |
| WEB-286 | WittyLog | takes effect at once | web/src/pages/settings/logs/LogModules.tsx:19-38,62-71 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: module level |
| WEB-287 | WittyLog | shown when the module has topics | web/src/pages/settings/logs/LogModules.tsx:41-55 | none | web | partial | web/src/app/settings/logs/Modules.tsx; API 7 modules declare no topics, so the only option is Every call (wms-modules request log), and no module was installed in the browser run |
| WEB-288 | WittyLog | Modules tab: Show what this module logged (opens the Viewer filtered to the module) | web/src/pages/settings/logs/LogModules.tsx:40 | none | web | partial | checked in headless Chromium at 1100 and 375 px against a fresh server with a module named only in app reports; no module was installed |
| WEB-289 | WittyLog | Modules tab: new modules notice with Dismiss (marks the new modules as seen) | web/src/pages/settings/logs/LogModules.tsx:64,72-74,77-84 | none | web | partial | web/src/app/settings/logs/Modules.tsx; wms-diag service::logs::tests::new_gone_and_returned_modules_are_noticed; no module was installed in the browser run |
| WEB-290 | WittyLog | Modules tab: “No longer installed” tag on a module that was removed | web/src/pages/settings/logs/LogModules.tsx:29 | none | web | partial | web/src/app/settings/logs/Modules.tsx; wms-diag service::logs::tests::new_gone_and_returned_modules_are_noticed; not seen in the browser |
| WEB-291 | WittyLog | Files tab: Where the logs are (shows the folder; Open folder, when the server can open it) | web/src/pages/settings/logs/Files.tsx:24-28 | none | web | partial | checked in headless Chromium at 1100 and 375 px against a fresh server: the folder and the Open folder button are shown; the button was not pressed, so no window was opened on the build machine |
| WEB-292 | WittyLog | saves the folder (“Log folder saved”); new lines go to the new folder, older files stay | web/src/pages/settings/logs/Files.tsx:17-35 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: a refused path, the folder dialog, a new folder, Default |
| WEB-293 | WittyLog | read-only note | web/src/pages/settings/logs/Files.tsx:36-39 | none | web | partial | web/src/app/settings/logs/Files.tsx; the fixed-folder note was not provoked |
| WEB-294 | WittyLog | “No log files yet” when empty | web/src/pages/settings/logs/Files.tsx:41-56 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: files listed; crates/wms-http/tests/diag.rs log_files_are_downloaded_by_name_only (compressed download) |
| WEB-295 | WittyLog | “No crashes” when empty | web/src/pages/settings/logs/Crashes.tsx:14-20,93-118 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server |
| WEB-296 | WittyLog crash report | Open or close the report text (read, marks it seen) | web/src/pages/settings/logs/Crashes.tsx:58-71,109,114 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: open a saved report |
| WEB-297 | WittyLog crash report | Download (the report text, and its parts: the last 10 minutes; what it was waiting for; execution trace) | web/src/pages/settings/logs/Crashes.tsx:110-111 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: report and parts downloaded |
| WEB-298 | WittyLog crash report | Delete (asks first: “The report … will be gone for good”) (`DELETE /api/logs/crashes/:id`) | web/src/pages/settings/logs/Crashes.tsx:73-123 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: delete asks first |
| WEB-299 | WittyLog | shows the newest unseen crash, not saved ones | web/src/pages/settings/logs/Crashes.tsx:32-50 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: an unclean stop |
| WEB-300 | WittyLog | choose the days (1, 3, 7 or 14; default 3) and Sanitize for sharing (on by default: names, addresses, paths, titles and passwords replaced with placeholders; off gives a warning that the copy is not sanitized); Download button names the file wittymediaserver-logs-sanitized.zip or wittymediaserver-logs.zip | web/src/pages/settings/logs/Bundle.tsx:13-14,33-58 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: ZIP downloaded, sanitized off renames it, days |
| WEB-301 | WittyLog | Download logs tab: preview of what sanitizing replaces (counts per kind: file paths, folders, titles, library names, account names, IP addresses, computer and web names, network card addresses, email addresses, logins, device names, encoded text) | web/src/pages/settings/logs/Bundle.tsx:16-30,46 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: counts and examples; wms-log bundle::tests::a_preview_shows_what_would_change |
| WEB-302 | `GET /m/:module/:page` (a page a module adds to the app, drawn by the module’s own bundle) | admin flag given to the module page; an address with a bad name or a page the module does not name shows nothing | web/src/pages/ModulePage.tsx:12-72 | none | web | partial | WMS#1100 web `npm run test:screens`: module-page-web, module-page-tv, module-not-installed, custom-page-desktop, custom-page-tv. A module's own web view in a sandboxed frame is not built: the web sends no moduleViews |
| WEB-303 | Module page host | per module per key | web/src/pages/ModulePage.tsx:55-58 | none | web | todo |  |
| WEB-304 | `GET /read/:id` (book reader, full screen) | kind decides the reader: EPUB reader (epub), PDF reader (pdf), comic reader (cbz); “No reader for … books is in use here” when no module reads that kind (administrators: Open the module store) | web/src/pages/Reader.tsx:88-187; web/src/App.tsx:175 | none | module WittyInk | todo |  |
| WEB-305 | Book reader | starts at the saved place | web/src/pages/Reader.tsx:124,135 | none | module WittyInk | todo |  |
| WEB-306 | Book reader | per book, per account | web/src/pages/Reader.tsx:136-141 | none | module WittyInk | todo |  |
| WEB-307 | Book reader | EPUB search; word definitions | web/src/pages/Reader.tsx:147-149 | none | module WittyInk | todo |  |
| WEB-308 | Book reader | settings of the reader and the reading kit; choices made while reading are saved | web/src/pages/Reader.tsx:103-121,150-156 | none | module WittyInk | todo |  |
| WEB-309 | Book reader | close (back to the previous page, or the book’s page) | web/src/pages/Reader.tsx:122,158 | none | module WittyInk | todo |  |
| WEB-310 | Book reader | problems reported to the server log (reader errors, grouped and limited) | web/src/pages/Reader.tsx:159-163 | none | module WittyInk | todo |  |
| WEB-311 | Book reader | load error with Back | web/src/pages/Reader.tsx:169 | none | module WittyInk | todo |  |
| WEB-312 | `GET /help` (Help index | the guide list is grouped in the side menu; the index page shows the guides by group; with no account or during setup, it is a public page with Back to the sign-in page | web/src/pages/HelpPage.tsx:22-60,78-81 | none | web | todo |  |
| WEB-313 | `GET /help/:guide` (one guide, from the server’s own guides, built into the app) | intro, “On this page” contents (when three or more sections), section links, Next guide link, All guides back link; “This guide couldn’t be loaded” when the text is missing; “There’s no guide here” for an unknown guide | web/src/pages/HelpPage.tsx:114-176; web/src/help/guides.ts | none | web | todo |  |
| WEB-314 | Help | shows the number of places found (“Nothing found for …”, “40 or more places”); each hit links to the guide part with the match marked; a failure says the guides can still be picked from the list | web/src/pages/HelpPage.tsx:26-28,62-75,83-112 | none | web | todo |  |
| WEB-315 | Help | current guide highlighted | web/src/pages/HelpPage.tsx:32-40 | none | web | todo |  |
| WEB-316 | Help guide | arrow keys move through the page: Up and Down go stop by stop (links, buttons, summaries, inputs) and scroll between them; Left and Right scroll wide tables and code blocks | web/src/pages/HelpPage.tsx:187-237 | none | web | todo |  |
| WEB-317 | Help guide | shown for guides with three or more sections; opens expanded for twelve sections or fewer | web/src/pages/HelpPage.tsx:162-167 | none | web | todo |  |
| WEB-318 | `GET /design` (Design system page, administrators only; others go to Home) | sections: Colour, Type, Buttons, Fields, Choices, Overlays, Messages, Cards, States, Progress, Tabs and more; a contents list at the top | web/src/pages/DesignPage.tsx:14-64; web/src/App.tsx:320 | none | web | todo |  |
| WEB-319 | Design system page | demonstration only; no data is saved | web/src/pages/DesignPage.tsx:49-171 | none | web | todo |  |
| WEB-320 | `GET /design/gaps` (every drawn page, administrators only; others go to Home) | the list of the drawn design pages, with each one’s link | web/src/spec/GapsReview.tsx:11-35; web/src/App.tsx:321 | none | web | todo |  |
| WEB-321 | `GET /design/gaps/:key` (one drawn page in the design review) | the page built from the same sample data, with a link back to All drawn pages; unknown keys go back to the list | web/src/spec/GapsReview.tsx:16-24; web/src/App.tsx:322 | none | web | todo |  |
| WEB-322 | Settings, Lyrics and music information (Music online; anchor `#lyrics` on Metadata/Appearance pages in Settings; also set up in first-time setup as Music step) | on or off; needs no key; a .lrc file or the tags are always used first | web/src/pages/MusicOnline.tsx:154-215; web/src/pages/MusicOnline.tsx:219-234 | none | web | todo |  |
| WEB-323 | Lyrics online | on or off; disabled while Find lyrics online is off | web/src/pages/MusicOnline.tsx:170-172 | none | web | todo |  |
| WEB-324 | Lyrics online | free text; empty means the public service; disabled while lyrics online is off | web/src/pages/MusicOnline.tsx:173-175 | none | web | todo |  |
| WEB-325 | Lyrics online | saved key field; masked once saved; disabled while lyrics online is off | web/src/pages/MusicOnline.tsx:176-177 | none | web | todo |  |
| WEB-326 | Music information online | on or off; credited on the artist’s page | web/src/pages/MusicOnline.tsx:179-180,231-232 | none | web | todo |  |
| WEB-327 | Vocal separation status (Look again | reports the separator found: set in configuration, installed, found on the machine, too small to run well (quick version used), or not installed (FFmpeg missing) | web/src/pages/MusicOnline.tsx:44-56,160-183 | none | web | todo |  |
| WEB-328 | Demucs for karaoke | shows the download size and sources; downloads uv, Python, Demucs and PyTorch, the model; `POST /api/karaoke/separator/install` (`?accel=cpu` when the card is off) | web/src/pages/MusicOnline.tsx:61-103,104-151 | none | module WittyPlay | todo |  |
| WEB-329 | Demucs for karaoke | Stop ends an install; Remove takes an installed one out | web/src/pages/MusicOnline.tsx:70-81,105-113,82-101 | none | module WittyPlay | todo |  |
| WEB-330 | Demucs for karaoke | removes it; “Demucs removed” | web/src/pages/MusicOnline.tsx:91,81 | none | module WittyPlay | todo |  |
| WEB-331 | Demucs for karaoke | shown when an installed separator has more than one choice; takes effect from the next song | web/src/pages/MusicOnline.tsx:93-100 | none | module WittyPlay | todo |  |
| WEB-332 | Demucs for karaoke | Not available here (when the machine can’t run it) | web/src/pages/MusicOnline.tsx:104 | none | module WittyPlay | todo |  |
| WEB-333 | Karaoke versions | default Automatically; the server makes the separated version when karaoke is opened and a separator is installed | web/src/pages/MusicOnline.tsx:186-192 | none | module WittyPlay | todo |  |
| WEB-334 | Karaoke versions | shows the space in use and the song count | web/src/pages/MusicOnline.tsx:193-200 | none | module WittyPlay | todo |  |
| WEB-335 | Karaoke versions | disabled when karaoke is set to Never or no separator is available | web/src/pages/MusicOnline.tsx:201-208 | none | module WittyPlay | todo |  |
| WEB-336 | Lyrics kept from online | one-time button; “Lyrics from online forgotten” | web/src/pages/MusicOnline.tsx:209-211 | none | web | todo |  |
| WEB-337 | Setup step Extras (separator) | choices saved as they are made | web/src/pages/MusicOnline.tsx:237-244 | none | module WittyPlay | todo |  |
| WEB-338 | `GET /settings/transcoding` (Settings, Live transcoding | page sections: quality mode, quality profile, encoder settings, hardware encoders, graphics chip work, graphics support, graphics devices found | web/src/pages/TranscodeSettings.tsx:26-157; web/src/spec/specs/transcode.ts | none | web | todo |  |
| WEB-339 | Live transcoding | on: files a device can play are sent untouched; off: every file goes through the processor | web/src/spec/specs/transcode.ts (directPlay); web/src/pages/TranscodeSettings.tsx:68,73 | none | web | todo |  |
| WEB-340 | Live transcoding | Easy shows the profile and maximum resolution; Advanced adds the rest; Expert shows the raw encoder options | web/src/spec/specs/transcode.ts:37,41-51; web/src/pages/TranscodeSettings.tsx:52,74 | none | web | todo |  |
| WEB-341 | Live transcoding | each names the hardware it suits | web/src/spec/specs/transcode.ts:17-21,42; web/src/pages/TranscodeSettings.tsx:75 | none | web | todo |  |
| WEB-342 | Live transcoding | Maximum resolution (Source, default; 480p; 720p; 1080p; 1440p; 2160p (4K)) | web/src/spec/specs/transcode.ts (maxHeight) | none | web | todo |  |
| WEB-343 | Live transcoding | Sound format while converting (AAC, default; MP3) | web/src/spec/specs/transcode.ts (audioCodec) | none | web | todo |  |
| WEB-344 | Live transcoding | processor encoders only; hardware encoders use their own nearest setting | web/src/spec/specs/transcode.ts:22,45 | none | web | todo |  |
| WEB-345 | Live transcoding | Quality level (slider 16 to 30, default 21; words: looks the same as the source, high, good, small files) | web/src/spec/specs/transcode.ts:46 | none | web | todo |  |
| WEB-346 | Live transcoding | Bitrate limit (No limit, default; 2M and other set rates) | web/src/spec/specs/transcode.ts (maxBitrate) | none | web | todo |  |
| WEB-347 | Live transcoding | Stereo sound bitrate (192 kb/s, default; 128 kb/s and other set rates) | web/src/spec/specs/transcode.ts (audioBitrate) | none | web | todo |  |
| WEB-348 | Live transcoding | Expert mode | web/src/spec/specs/transcode.ts (ffmpegVideoArgs) | none | web | todo |  |
| WEB-349 | Live transcoding | Expert mode | web/src/spec/specs/transcode.ts (ffmpegOutputArgs) | none | web | todo |  |
| WEB-350 | Live transcoding | shows each encoder’s status (working, device, not included in this FFmpeg build, not supported on this operating system, testing, not found) | web/src/pages/TranscodeSettings.tsx:54-55,82-96 | none | web | todo |  |
| WEB-351 | Live transcoding | shows the tasks the chip can take from the processor, each tested with a small job; a note on which encoder new streams use | web/src/pages/TranscodeSettings.tsx:56-57,97-122 | none | web | todo |  |
| WEB-352 | Live transcoding | read-only | web/src/pages/TranscodeSettings.tsx:123-136 | none | web | todo |  |
| WEB-353 | Live transcoding | read-only | web/src/pages/TranscodeSettings.tsx:137-150 | none | web | todo |  |
| WEB-354 | Live transcoding | appears when a change is waiting; saves all settings on the page | web/src/pages/TranscodeSettings.tsx:60,154 | none | web | todo |  |
| WEB-355 | Live transcoding | system state read (`GET /api/system`) with repeat reads every 2 seconds until the first hardware test finishes | web/src/pages/TranscodeSettings.tsx:35-48 | none | web | todo |  |
| WEB-356 | `GET /settings/appearance` and its parts (Settings, Appearance and branding; layout editor and themes are for the other sweep) | sections: Look (layout), Layout editor, Theme, Colour overrides, Name and logo, Playing on this device (player look), WittyTV look; language for administrators | web/src/pages/AppearanceSettings.tsx; web/src/pages/settings/SettingsPage.tsx:231-235 | none | web | todo |  |
| WEB-357 | Layout editor (“Edit layout”, opened from Settings, Appearance; also `/settings/appearance#look`) | layout and view options belong to the other sweep | web/src/pages/ShellEditor.tsx:1-82; web/src/shell/ShellEditorHost | none | web | todo |  |
| WEB-358 | `GET /settings` (Settings home, the menu of groups and rows; on phones it is the You page) | groups: Account; Household; Yours; Modules; On this device; Server; Maintenance; Help and about; rows hidden or shown per person and device | web/src/pages/settings/menu/SettingsMenu.tsx:129-268; web/src/pages/settings/menu/table.ts; pkg/sdui/data/settingsmenu.json | none | web | todo |  |
| WEB-359 | Settings menu | shown in the person block | web/src/pages/settings/menu/SettingsMenu.tsx:180-199 | none | web | todo |  |
| WEB-360 | Settings menu | TV only | web/src/pages/settings/menu/SettingsMenu.tsx:198 | none | web | todo |  |
| WEB-361 | Settings menu | wide screens and TV; also the This server block | web/src/pages/settings/menu/SettingsMenu.tsx:199,207,232 | none | web | todo |  |
| WEB-362 | Settings menu | native shell only | web/src/pages/settings/menu/SettingsMenu.tsx:231 | none | web | todo |  |
| WEB-363 | Settings menu | read-only summary | web/src/pages/settings/menu/SettingsMenu.tsx:219-232 | none | web | todo |  |
| WEB-364 | Settings menu rows, Account group | Account | web/src/pages/settings/menu/table.ts; pkg/sdui/data/settingsmenu.json | none | web | todo |  |
| WEB-365 | Settings menu rows, Account group | Account | settingsmenu.json | none | web | todo |  |
| WEB-366 | Settings menu rows, Account group | Account | settingsmenu.json | none | web | todo |  |
| WEB-367 | Settings menu rows, Account group | Account | settingsmenu.json | none | web | todo |  |
| WEB-368 | Settings menu rows, Household group | Household | settingsmenu.json | none | web | todo |  |
| WEB-369 | Settings menu rows, Household group | Household | settingsmenu.json | none | web | todo |  |
| WEB-370 | Settings menu rows, Household group | Household | settingsmenu.json | none | web | todo |  |
| WEB-371 | Settings menu rows, Yours group | Yours | settingsmenu.json | none | web | todo |  |
| WEB-372 | Settings menu rows, Yours group | Yours | settingsmenu.json | none | web | todo |  |
| WEB-373 | Settings menu rows, Yours group | Yours | settingsmenu.json | none | web | todo |  |
| WEB-374 | Settings menu rows, Yours group | Yours | settingsmenu.json | none | web | todo |  |
| WEB-375 | Settings menu rows, Yours group | Yours | settingsmenu.json | none | web | todo |  |
| WEB-376 | Settings menu rows, Yours group | Yours | settingsmenu.json | none | web | todo |  |
| WEB-377 | Settings menu rows, Yours group | Yours | settingsmenu.json | none | module WittyPlay | todo |  |
| WEB-378 | Settings menu rows, Yours group | Yours | settingsmenu.json | none | module WittyPlay | todo |  |
| WEB-379 | Settings menu rows, Yours group | Yours | settingsmenu.json | none | web | todo |  |
| WEB-380 | Settings menu rows, Yours group | Yours | settingsmenu.json | none | web | todo |  |
| WEB-381 | Settings menu rows, Modules group | Modules | settingsmenu.json | none | web | todo |  |
| WEB-382 | Settings menu rows, Modules group | Modules | settingsmenu.json | none | web | todo |  |
| WEB-383 | Settings menu rows, On this device group | On this device | settingsmenu.json | none | web | todo |  |
| WEB-384 | Settings menu rows, On this device group | On this device | settingsmenu.json | none | web | todo |  |
| WEB-385 | Settings menu rows, On this device group | On this device | settingsmenu.json | none | web | todo |  |
| WEB-386 | Settings menu rows, On this device group | On this device | settingsmenu.json | none | web | todo |  |
| WEB-387 | Settings menu rows, On this device group | On this device | settingsmenu.json | none | web | todo |  |
| WEB-388 | Settings menu rows, On this device group | On this device | settingsmenu.json | none | web | todo |  |
| WEB-389 | Settings menu rows, On this device group | On this device | settingsmenu.json | none | web | todo |  |
| WEB-390 | Settings menu rows, Server group | Server; server-driven page | settingsmenu.json | none | web | todo |  |
| WEB-391 | Settings menu rows, Server group | Server | settingsmenu.json | none | web | todo |  |
| WEB-392 | Settings menu rows, Server group | Server | settingsmenu.json | none | web | todo |  |
| WEB-393 | Settings menu rows, Server group | Server | settingsmenu.json | none | web | todo |  |
| WEB-394 | Settings menu rows, Server group | Server | settingsmenu.json | none | web | todo |  |
| WEB-395 | Settings menu rows, Server group | Server | settingsmenu.json | none | module WittyTuner | todo |  |
| WEB-396 | Settings menu rows, Server group | Server | settingsmenu.json | none | module WittyPlay | todo |  |
| WEB-397 | Settings menu rows, Server group | Server | settingsmenu.json | none | module WittyRigs | todo |  |
| WEB-398 | Settings menu rows, Server group | Server | settingsmenu.json | none | web | todo |  |
| WEB-399 | Settings menu rows, Server group | Server | settingsmenu.json | none | web | todo |  |
| WEB-400 | Settings menu rows, Server group | Server | settingsmenu.json | none | web | todo |  |
| WEB-401 | Settings menu rows, Server group | Server | settingsmenu.json | none | web | todo |  |
| WEB-402 | Settings menu rows, Server group | Server | settingsmenu.json | none | web | todo |  |
| WEB-403 | Settings menu rows, Server group | Server | settingsmenu.json | none | web | todo |  |
| WEB-404 | Settings menu rows, Server group | Server | settingsmenu.json | none | web | todo |  |
| WEB-405 | Settings menu rows, Server group | Server | settingsmenu.json | none | module WittyRigs | todo |  |
| WEB-406 | Settings menu rows, Maintenance group | Maintenance | settingsmenu.json | none | web | todo |  |
| WEB-407 | Settings menu rows, Maintenance group | Maintenance | settingsmenu.json | none | web | todo |  |
| WEB-408 | Settings menu rows, Maintenance group | Maintenance | settingsmenu.json | none | web | todo |  |
| WEB-409 | Settings menu rows, Maintenance group | Maintenance | settingsmenu.json | none | web | todo |  |
| WEB-410 | Settings menu rows, Maintenance group | Maintenance; danger style | settingsmenu.json | none | web | todo |  |
| WEB-411 | Settings menu rows, Help and about group | Help | settingsmenu.json | none | web | todo |  |
| WEB-412 | Settings menu rows, Help and about group | Help | settingsmenu.json | none | web | todo |  |
| WEB-413 | Settings menu rows, Help and about group | Help | settingsmenu.json | none | web | todo |  |
| WEB-414 | Settings menu rows, Help and about group | Help | settingsmenu.json | none | web | todo |  |
| WEB-415 | Settings menu rows, Help and about group | Help | settingsmenu.json | none | web | todo |  |
| WEB-416 | Settings side menu (on every Settings page, on wide screens) | rows hidden for a person without the feature or admin rights | web/src/pages/SettingsPage.tsx:144-220 | none | web | todo |  |
| WEB-417 | Settings search (“Search settings”) | finds settings pages and settings in them; Enter opens the first result; arrows or Tab reach the rest; Escape or the clear button empties it; a count is announced; no match offers Search Help | web/src/pages/settings/SettingsSearch.tsx:12-51; web/src/pages/settings/searchIndex.ts | web/src/pages/settings/searchIndex.test.mjs:none | web | todo |  |
| WEB-418 | Settings | unseen crash notice (for administrators, on every Settings page but WittyLog) with a link to the crash reports and a Dismiss button (`POST /api/logs/crashes/:id/seen`) | web/src/pages/SettingsPage.tsx:171-184,212-216 | none | web | done | checked in headless Chromium at 1100 and 375 px against a fresh server: the notice on General; web/src/app/settings/logs/Notice.tsx |
| WEB-419 | Settings | Back link to the Settings home (on each page) | web/src/pages/SettingsPage.tsx:210 | none | web | todo |  |
| WEB-420 | Settings | update banner and module choice banner shown on every Settings page except About | web/src/pages/SettingsPage.tsx:218-219 | none | web | todo |  |
| WEB-421 | Settings | admin-only sections hidden from others | web/src/pages/SettingsPage.tsx:137-158,187-193 | none | web | todo |  |
| WEB-422 | Settings routes (each a page of Settings) | /settings/libraries (Libraries); /settings/pages (Pages and menu); /settings/metadata; /settings/playback; /settings/quality; /settings/channels (Live TV settings); /settings/transcoding; /settings/library-transcoding; /settings/appearance; /settings/users; /settings/sharing; /settings/logs; /settings/network; /settings/data-folder; /settings/remote; /settings/security; /settings/activity; /settings/notifications; /settings/diagnoser; /settings/backup; /settings/repair; /settings/health (library health); /settings/reset; /settings/modules (module store); /settings/module-settings; /settings/module-settings/:module; /settings/modules/store (older browse); /settings/modules/store/:id and /:store/:id (module store page); /settings/modules/stores (other stores); /settings/about; /settings/legal | web/src/pages/SettingsPage.tsx:222-259 | none | web | todo |  |
| WEB-423 | Settings redirects (old addresses) | /settings/server → Metadata; /settings/theme, themes, look, looks → Appearance Theme; /settings/colours, colors → Appearance colours; /settings/wittytv, tv-look → Appearance WittyTV look; /settings/metadata-files → Repair files tab; any other address → Libraries (administrators) or Users | web/src/pages/SettingsPage.tsx:228,233-235,246,260 | none | web | todo |  |
| WEB-424 | Settings | `/settings/open/...` pages (a page with an address elsewhere, such as Sign in a TV, opened inside Settings with the menu beside it) | web/src/pages/settings/open.ts; web/src/App.tsx:264-265 | none | web | todo |  |
| WEB-425 | Settings | Users is the fallback | web/src/pages/SettingsPage.tsx:194 | none | web | todo |  |
| WEB-426 | Settings | Libraries page (manage libraries) — see the next section for its rows | web/src/pages/SettingsPage.tsx:267-284 | none | web | todo |  |
| WEB-427 | Settings, Libraries (`/settings/libraries`; also `/manage/libraries` from the menu) | “No libraries yet” with Add your first library when empty | web/src/pages/SettingsPage.tsx:338-430 | none | web | todo |  |
| WEB-428 | Libraries | kinds: Movies; TV shows; DVDs, Blu-rays & CDs; Anime; Music; Audiobooks; Podcasts; Books & comics; Home videos; Photos (module WittyPhotos); Vertical videos; Creator videos; Music videos & concerts; Internet radio; Commercials; plus module kinds | web/src/pages/SettingsPage.tsx:269-287,417-421 | none | web | todo |  |
| WEB-429 | Libraries | Folders of the same kind (grouping: Combine into one library (default) or New folders become libraries of their own; `PUT /api/settings` libraryGrouping) | web/src/pages/SettingsPage.tsx:345-349,370-371 | none | web | todo |  |
| WEB-430 | Libraries | Edit a library (opens the library editor: name, folders, settings) | web/src/pages/SettingsPage.tsx:398,422 | none | web | todo |  |
| WEB-431 | Libraries | Scan (scan control per library: a scan for changes, or a full scan) | web/src/pages/SettingsPage.tsx:397; web/src/components/ScanControl.tsx | none | web | todo |  |
| WEB-432 | Libraries | per library, disabled while scanning | web/src/pages/SettingsPage.tsx:399,414-415 | none | web | todo |  |
| WEB-433 | Libraries | one action for all libraries; disabled while any scan runs | web/src/pages/SettingsPage.tsx:410-411 | none | web | todo |  |
| WEB-434 | Libraries | not for radio or podcast libraries; disabled while scanning or read-only | web/src/pages/SettingsPage.tsx:400,357-358 | none | web | todo |  |
| WEB-435 | Libraries | Remove a library (asks first; files stay on disk; `DELETE /api/libraries/:id`) | web/src/pages/SettingsPage.tsx:402,351-354 | none | web | todo |  |
| WEB-436 | Libraries | commercials libraries only, plus the explanation text | web/src/pages/SettingsPage.tsx:290-301,293 | none | web | todo |  |
| WEB-437 | Libraries | on by default; shown for kinds that read .nfo files | web/src/pages/SettingsPage.tsx:303-317,308 | none | web | todo |  |
| WEB-438 | Libraries | off: uploads, details and pictures may be saved beside the files; on: nothing is written into the folders; not for radio libraries | web/src/pages/SettingsPage.tsx:319-335,323-332 | none | web | todo |  |
| WEB-439 | Settings, Metadata and artwork (`/settings/metadata`) | page sections: built-in agents, music online (see Lyrics and music information), custom agents, logos, listings, anime, artwork, saving information, convert a library | web/src/pages/settings/Metadata.tsx:26-110 | none | web | todo |  |
| WEB-440 | Metadata | Fix matches link (to `/fix-matches`) | web/src/pages/settings/Metadata.tsx:35 | none | web | todo |  |
| WEB-441 | Metadata built-in agent | on or off | web/src/pages/settings/Metadata.tsx:38-39 | none | web | todo |  |
| WEB-442 | Metadata built-in agent | on or off | web/src/pages/settings/Metadata.tsx:41-42 | none | web | todo |  |
| WEB-443 | Metadata built-in agent | on or off | web/src/pages/settings/Metadata.tsx:44-45 | none | web | todo |  |
| WEB-444 | Metadata | on or off | web/src/pages/settings/Metadata.tsx:47-48 | none | module WittyRigs | todo |  |
| WEB-445 | Metadata built-in agent | on or off | web/src/pages/settings/Metadata.tsx:50-51 | none | web | todo |  |
| WEB-446 | Metadata built-in agent | shows “Always on”, no switch | web/src/pages/settings/Metadata.tsx:53-54 | none | web | todo |  |
| WEB-447 | Metadata built-in agent | key typed or kept; a saved key is never shown again; “Key accepted” on a good test | web/src/pages/settings/Metadata.tsx:56-57,115-145 | none | web | todo |  |
| WEB-448 | Metadata built-in agent | same as TMDB | web/src/pages/settings/Metadata.tsx:58-59,115-145 | none | web | todo |  |
| WEB-449 | Metadata | agents of a web address that answers with JSON; “No custom agents yet” when none | web/src/pages/settings/Metadata.tsx:64,155-186 | none | web | todo |  |
| WEB-450 | Metadata custom agent dialog | Save enabled once a name, address and kind are set | web/src/pages/settings/Metadata.tsx:208-238 | none | web | todo |  |
| WEB-451 | Metadata | Logos (logo settings, see the Logos rows) and Listings (TV listings settings, see the Live TV rows) | web/src/pages/settings/Metadata.tsx:66-67 | none | web | todo |  |
| WEB-452 | Metadata anime | Where anime from TV libraries appears (Anime and TV libraries, default; Only the Anime library) | web/src/pages/settings/Metadata.tsx:70-83 | none | web | todo |  |
| WEB-453 | Metadata anime | Title language (English, default; Rōmaji; Japanese) | web/src/pages/settings/Metadata.tsx:76-82 | none | web | todo |  |
| WEB-454 | Metadata artwork | When a film or video has no poster (A frame from the video, default; A poster made from its title; Nothing: a plain card) | web/src/pages/settings/Metadata.tsx:86-92 | none | web | todo |  |
| WEB-455 | Metadata saving | on or off | web/src/pages/settings/Metadata.tsx:96-98 | none | web | todo |  |
| WEB-456 | Metadata saving | on or off | web/src/pages/settings/Metadata.tsx:99-101 | none | web | todo |  |
| WEB-457 | Metadata | ConvertPanel | web/src/pages/settings/Metadata.tsx:103-105 | none | web | todo |  |
| WEB-458 | Metadata | Save changes (SaveBar: save or discard) | web/src/pages/settings/Metadata.tsx:107 | none | web | todo |  |
| WEB-459 | Settings, Playback and discs (`/settings/playback`) | viewers pick a speed in every player; voices keep their pitch | web/src/pages/settings/Playback.tsx:26-29 | none | web | todo |  |
| WEB-460 | Playback | the default for every show; a show can change it on its own page | web/src/pages/settings/Playback.tsx:31-34 | none | web | todo |  |
| WEB-461 | Playback | Robust keeps playback smooth by measuring the viewer’s connection (`remoteStreaming`) | web/src/pages/settings/Playback.tsx:41,55-58 | none | web | todo |  |
| WEB-462 | Playback | saved in this browser only; wins over the server’s choice | web/src/pages/settings/Playback.tsx:59-61 | none | web | todo |  |
| WEB-463 | Playback | Save changes (SaveBar) | web/src/pages/settings/Playback.tsx (SaveBar) | none | web | todo |  |
| WEB-464 | Settings, Video quality (`/settings/quality`; the picture size and data rate films, episodes, discs, live TV and WittyTV channels play at) | saved to the account (`PUT /api/me/streaming`); “Saved” or the error reloads | web/src/pages/settings/StreamQuality.tsx:30-41,48-62,65-72 | none | web | todo |  |
| WEB-465 | Video quality | saved in this browser only; the player’s Quality menu changes these | web/src/pages/settings/StreamQuality.tsx:74-80 | none | web | todo |  |
| WEB-466 | Video quality | read-only text | web/src/pages/settings/StreamQuality.tsx:82-86,124-130 | none | web | todo |  |
| WEB-467 | Streaming limits for a profile (dialog from Profiles, administrators) | Save (`PUT /api/users/:id/stream-limits`) | web/src/pages/settings/StreamQuality.tsx:92-122 | none | web | todo |  |
| WEB-468 | Settings, Network (`/settings/network`) | Port section: change it if another program uses it; the server checks the port; saved to the plain-text settings file; restart needed; addresses at home list; “Some lines of the settings file were skipped” notice | web/src/pages/settings/Network.tsx:10-40; web/src/components/PortSetting.tsx | none | web | todo |  |
| WEB-469 | Network | read-only | web/src/pages/settings/Network.tsx:34-40 | none | web | todo |  |
| WEB-470 | Settings, Data folder (`/settings/data-folder`) | Where it is now: folder, size, parts kept apart (set in the settings file or environment), synced folder notice, last move result, old copy | web/src/pages/settings/DataFolder.tsx:38-103 | none | web | todo |  |
| WEB-471 | Data folder | asks first (“Move your data?”); the server stops and restarts; progress shown; Choose again when a move fails; Cancel it (cancel a waiting move, `DELETE /api/data-location/request`) | web/src/pages/settings/DataFolder.tsx:50-68,95-103 | none | web | todo |  |
| WEB-472 | Data folder | Delete old copy (after a move; asks for the owner’s password and authenticator code; `POST /api/data-location/old/delete`) | web/src/pages/settings/DataFolder.tsx:70-76,91-92 | none | web | todo |  |
| WEB-473 | Settings, Sign-in and security (`/settings/security`) | Sign out one device; Sign out the others (everywhere except this device, asks first) | web/src/pages/settings/Security.tsx:23-61 | none | web | done | web/src/app/settings/YourAccount.tsx; `DELETE /sessions`; `one_press_signs_out_every_other_device` in crates/wms-http/tests/flows.rs. The page is Your account. |
| WEB-474 | Security | off or on (`GET /api/me/2fa`; `POST /api/me/2fa/setup`, `/confirm`, `/disable`) | web/src/pages/settings/Security.tsx:60-100 | none | web | done | web/src/app/settings/YourAccount.tsx; Two-factor is on Your account; the operations are tested in crates/wms-http/tests/flows.rs. |
| WEB-475 | Security | lists profiles that use two-factor sign-in (not the administrator’s own) | web/src/pages/settings/Security.tsx:108-122 | none | web | partial | crates/wms-http/tests/flows.rs: two_factor_sign_in; People shows a Two-factor tag and Reset two-factor, checked in the browser; the Security page comes with RS7 |
| WEB-476 | Settings, Remote access (`/settings/remote`) | read-only status with a Go there link to the relevant step | web/src/pages/settings/RemoteAccess.tsx:59-200 | none | web | todo |  |
| WEB-477 | Remote access | Copy per address (`Copy {value}`) | web/src/pages/settings/RemoteAccess.tsx:76-80,196-207 | none | web | todo |  |
| WEB-478 | Remote access | `PUT /api/remote` for each change; a confirmation asked before turning the internet on or closing the HTTPS port | web/src/pages/settings/RemoteAccess.tsx:222-300 | none | web | todo |  |
| WEB-479 | Remote access | Home network only confirmation (asks when you are away from home: connections away are refused at once) | web/src/pages/settings/RemoteAccess.tsx:228-229 | none | web | todo |  |
| WEB-480 | Remote access | Private network app: Tailscale / NetBird (a segmented choice, saves the method) | web/src/pages/settings/RemoteAccess.tsx:259-265 | none | web | todo |  |
| WEB-481 | Remote access | Way in from the internet (A port on your router, default; A reverse proxy you already run; A rented server (VPS)) | web/src/pages/settings/RemoteAccess.tsx:272-288 | none | web | todo |  |
| WEB-482 | Remote access (router) | Check my router (asks the home router what it can do; changes nothing; `POST /api/remote/router`) | web/src/pages/settings/RemoteAccess.tsx:359-380,373-374 | none | web | todo |  |
| WEB-483 | Remote access (router) | disabled while HTTPS is off | web/src/pages/settings/RemoteAccess.tsx:383-392,384 | none | web | todo |  |
| WEB-484 | Remote access (router) | the server renews it by itself; picks up renewed files within a minute | web/src/pages/settings/RemoteAccess.tsx:326-347 | none | web | todo |  |
| WEB-485 | Remote access (router) | free text | web/src/pages/settings/RemoteAccess.tsx:365,330 | none | web | todo |  |
| WEB-486 | Remote access (proxy) | forwarded addresses believed from the listed machines only | web/src/pages/settings/RemoteAccess.tsx:409-412,424-429 | none | web | todo |  |
| WEB-487 | Remote access (VPS) | guidance with the Save of the trusted proxy form | web/src/pages/settings/RemoteAccess.tsx:436-446 | none | web | todo |  |
| WEB-488 | Remote access | guidance; the check result shows on the status | web/src/pages/settings/RemoteAccess.tsx:396,429,446 | none | web | todo |  |
| WEB-489 | Remote access | holds the private connection, devices that connect away from home, private networks, and proxy options | web/src/pages/settings/RemoteAccess.tsx:141 | none | web | todo |  |
| WEB-490 | Settings, Sharing and photos (`/settings/sharing`; also Share links and Remote control and Watch party in the menu) | on or off | web/src/pages/settings/Sharing.tsx:23-25 | none | web | todo |  |
| WEB-491 | Sharing | disabled while uploads are off | web/src/pages/settings/Sharing.tsx:27-30 | none | web | todo |  |
| WEB-492 | Sharing | per account across galleries; administrators have no limit | web/src/pages/settings/Sharing.tsx:32-35 | none | web | todo |  |
| WEB-493 | Sharing | on or off | web/src/pages/settings/Sharing.tsx:38-41 | none | web | todo |  |
| WEB-494 | Sharing | shown as planned and not available; disabled switch | web/src/pages/settings/Sharing.tsx:44-46 | none | web | todo |  |
| WEB-495 | Sharing | administrators: Everyone’s (list all people’s links) | web/src/pages/settings/Sharing.tsx:57-70 | none | web | todo |  |
| WEB-496 | Sharing | End link (asks first; anyone with it can no longer open it; DELETE /api/shares/:id) | web/src/pages/settings/Sharing.tsx:61-62,70 | none | web | todo |  |
| WEB-497 | Sharing | on or off (remoteControl) | web/src/pages/settings/RemoteControl.tsx:41-43 | none | web | todo |  |
| WEB-498 | Sharing | shown for other profiles; dimmed when remote control is off | web/src/pages/settings/RemoteControl.tsx:28-29 | none | web | todo |  |
| WEB-499 | Sharing | on or off | web/src/pages/settings/RemoteControl.tsx:47-49 | none | web | todo |  |
| WEB-500 | Sharing | disabled while watch parties are off | web/src/pages/settings/RemoteControl.tsx:51-53 | none | web | todo |  |
| WEB-501 | Settings, Activity (`/settings/activity`) | On this server: Activity button (switch, on by default; off hides it from everyone); Who else can see it (Only administrators, default; Adult profiles too; Everyone, including kids and guests); Who else can see statistics (for WittyStats and the apps; same three choices, default Only administrators) | web/src/pages/settings/Activity.tsx:16-75 | none | web | todo |  |
| WEB-502 | Activity | On this account: Show the activity button (switch per person; read-only views for some accounts) | web/src/pages/settings/Activity.tsx:25,30-37 | none | web | todo |  |
| WEB-503 | Activity | the oldest goes first when either limit is reached | web/src/pages/settings/Activity.tsx:77-83 | none | web | todo |  |
| WEB-504 | Activity | Clear history (Clear history button; asks first; WittyLog keeps its own record) | web/src/pages/settings/Activity.tsx:52-53,84-85 | none | web | todo |  |
| WEB-505 | Settings, Notifications (`/settings/notifications`) | What you’re told about: New episodes (a scan finds new episodes of a show you can watch); Recordings (a set-up recording finishes or fails); Failed scans (a library scan stops on an error); Module updates; Server updates (each on or off per profile) | web/src/pages/settings/Notifications.tsx:36-39; web/src/notes.ts:101-107 | none | web | todo |  |
| WEB-506 | Notifications (administrators, on a web browser only) | Email channel (switch; send to an address; mail server; Security (STARTTLS, usually port 587; TLS, usually port 465; None: this machine only); Port; User name; Password (kept unless a new one is typed); From address) | web/src/pages/settings/Notifications.tsx:76-98 | none | web | todo |  |
| WEB-507 | Notifications (administrators) | Webhook channel (switch; the address; optional secret that signs each delivery) | web/src/pages/settings/Notifications.tsx:99-104 | none | web | todo |  |
| WEB-508 | Notifications (administrators) | Save (saves channels) and Send a test (sends to the email and webhook) | web/src/pages/settings/Notifications.tsx:70-76,108-109 | none | web | todo |  |
| WEB-509 | Settings, Private connections (PeerToPeer; anchor #p2p, under Remote access) | turn on (accept the list of outside services that help connections; off by default) or turn off; Test my connection (up to a minute) | web/src/pages/settings/PeerToPeer.tsx:143-269 | none | web | todo |  |
| WEB-510 | Private connections | Devices that may connect (paired devices; Remove per device, asks first); Only paired devices can connect (switch; off lets any device with the connection ID reach the sign-in page; asks first) | web/src/pages/settings/PeerToPeer.tsx:184-200,240 | none | web | todo |  |
| WEB-511 | Private connections | Make a new connection ID (asks for password and code; every device must learn the new ID) and copy the ID | web/src/pages/settings/PeerToPeer.tsx:203-209 | none | web | todo |  |
| WEB-512 | Private connections | a hosted relay is not yet available | web/src/pages/settings/PeerToPeer.tsx:83-120 | none | web | todo |  |
| WEB-513 | Settings, Repair (`/settings/repair`; tabs Check (default) and Files, `?tab=files`) | Check again / Stop (runs the checks) | web/src/pages/settings/Repair.tsx:76-176 | none | web | done | web/src/app/settings/Repair.tsx; crates/wms-http/tests/care.rs:the_health_checks_run_all_or_some (the Files tab is WEB-515) |
| WEB-514 | Repair | safety labels (What the fix does / What to do; Not checked) | web/src/pages/settings/Repair.tsx:199-226 | none | web | done | web/src/app/settings/Repair.tsx; crates/wms-http/tests/care.rs:a_fix_that_is_not_marked_safe_takes_the_password |
| WEB-515 | Repair | Files tab (MetadataFolder: where metadata files are kept, see Metadata folder rows) | web/src/pages/settings/Repair.tsx:74,78 | none | web | todo |  |
| WEB-516 | Settings, Reset this server (`/settings/reset`) | What happens to what’s there now: Keep the copy (default) or Delete everything; type RESET to confirm; Reset this server (asks password and code; the server restarts) | web/src/pages/settings/Reset.tsx:61-163 | none | web | done | web/src/app/settings/Reset.tsx; crates/wms-http/tests/care.rs:a_reset_is_asked_for_shown_and_taken_back |
| WEB-517 | Reset | shown only when a reset is waiting | web/src/pages/settings/Reset.tsx:103,123 | none | web | done | web/src/app/settings/Reset.tsx; crates/wms-http/tests/care.rs:a_reset_is_asked_for_shown_and_taken_back |
| WEB-518 | Reset | Copies from earlier resets (list of kept copies: Bring it back (replaces what is on this server now; asks password and code) and Delete copy) | web/src/pages/settings/Reset.tsx:98-99,168-173 | none | web | done | web/src/app/settings/Reset.tsx; crates/wms-http/tests/care.rs:a_copy_from_a_reset_is_listed_and_deleted; crates/wms-http/tests/backup.rs:undoing_and_bringing_back_a_copy_need_a_copy_and_the_password |
| WEB-519 | Reset | Go to Backup (link; make a backup first) | web/src/pages/settings/Reset.tsx:126 | none | web | done | web/src/app/settings/Reset.tsx |
| WEB-520 | Settings, Updates (`/settings/updates`; the server’s own updates) | Check for updates (Check now; “You have the newest version”) | web/src/pages/settings/Updates.tsx:77,91 | none | web | done | web/src/app/settings/Updates.tsx; `a_newer_release_is_found_and_the_answer_is_reused` in crates/wms-update/src/tests.rs |
| WEB-521 | Updates | on or off | web/src/pages/settings/Updates.tsx:91 | none | web | done | web/src/app/settings/Updates.tsx; The `updateCheck` setting; `the_check_sleeps_until_due_and_follows_the_setting` |
| WEB-522 | Updates | shows download, verify and install progress; “Try again” on a failed download; the server keeps running its version on failure | web/src/pages/settings/Updates.tsx:82-127,171-181 | none | web | done | web/src/app/settings/Updates.tsx; crates/wms-http/tests/update.rs |
| WEB-523 | Updates | Release page on GitHub (link) and What’s new (versions since yours, expandable) | web/src/pages/settings/Updates.tsx:141,239-242 | none | web | done | web/src/app/settings/Updates.tsx; `what_changed_comes_from_the_changelog_or_else_from_the_releases` |
| WEB-524 | Updates | Docker users see Docker Compose and docker run steps instead | web/src/pages/settings/Updates.tsx:185-225 | none | web | done | web/src/app/settings/Updates.tsx; The image comes from the server |
| WEB-525 | Settings, Modules (`/settings/modules`; the module store) | filters All, Installed, Not installed, Updates; Check for updates (when filter is Updates) | web/src/pages/settings/Modules.tsx:48-51,283 | none | web | todo |  |
| WEB-526 | Modules | Open a module (Open; opens its settings page) | web/src/pages/settings/Modules.tsx:334 | none | web | todo |  |
| WEB-527 | Modules | each action is disabled while the module works | web/src/pages/settings/Modules.tsx:381-529,509-529,692-751 | none | web | todo |  |
| WEB-528 | Modules | Custom modules: Install from a file (InstallFromFile) and install from a repository with a key (repo and key; trust confirmation; password and code) | web/src/pages/settings/Modules.tsx:297,628-637; web/src/pages/settings/store/InstallFromFile.tsx | none | web | todo |  |
| WEB-529 | Modules | read-only list | web/src/pages/settings/Modules.tsx:292 | none | web | todo |  |
| WEB-530 | Modules | Rename a kind (module-provided kind label: Edit, Save, Use the usual name, Cancel) | web/src/pages/settings/Modules.tsx:425-436 | none | web | todo |  |
| WEB-531 | Modules | Go back to the official version (for a module installed from another source) | web/src/pages/settings/Modules.tsx:566 | none | web | todo |  |
| WEB-532 | Modules | Update notice dialog (Update, Check, Remove; each confirms) | web/src/pages/settings/Modules.tsx:90-91,465-467 | none | web | todo |  |
| WEB-533 | Settings, Backup (`/settings/backup`; tabs Back up, Restore, and folder settings) | Back up now (makes a ZIP of data and metadata; Stop while running; “No backup was made” on failure) | web/src/pages/settings/Backup.tsx:124-216 | none | web | done | web/src/app/settings/Backup.tsx; crates/wms-http/tests/backup.rs:a_backup_is_made_in_the_background_and_listed |
| WEB-534 | Backup | Backups on this server (list: Download (asks), Restore, Delete (asks password and code)) | web/src/pages/settings/Backup.tsx:253-278 | none | web | done | web/src/app/settings/Backup.tsx; crates/wms-http/tests/backup.rs:a_backup_leaves_by_a_short_link_and_is_deleted |
| WEB-535 | Backup | inspection shows addresses contacted, left out, hand-edited files, problems and sign-in/key effects | web/src/pages/settings/Backup.tsx:490-504,531-544 | none | web | done | web/src/app/settings/Restore.tsx |
| WEB-536 | Backup | Restore this backup (confirm by typing RESTORE; password and code; disabled until every needed item is set) | web/src/pages/settings/Backup.tsx:535-544 | none | web | done | web/src/app/settings/Restore.tsx |
| WEB-537 | Backup | Undo the last restore (Keep things as they are; Undo; password and code) and Cancel it (cancel a waiting restore) | web/src/pages/settings/Backup.tsx:485,569-583 | none | web | done | web/src/app/settings/Restore.tsx; crates/wms-http/tests/backup.rs:undoing_and_bringing_back_a_copy_need_a_copy_and_the_password |
| WEB-538 | Backup | empty uses the data folder | web/src/pages/settings/Backup.tsx:309-322 | none | web | done | web/src/app/settings/Backup.tsx |
| WEB-539 | Settings, Library health (`/settings/library-health`) | Files that have gone; No match; Possible duplicates; Odd file names; NFO files that can’t be read; No artwork; Files that can’t be read; Files that end early | web/src/pages/settings/LibraryHealth.tsx:24-31,143-173 | none | web | todo |  |
| WEB-540 | Library health | Check again / Check (runs a check; Stop while running) and Look for matches for all (unmatched group) | web/src/pages/settings/LibraryHealth.tsx:160-164 | none | web | todo |  |
| WEB-541 | Library health | per row actions: Scan again, Forget (asks; “Forget {title}?”), Choose the match, Leave it unmatched, Keep as version, Edit, Naming rules, Fetch again, Read it again, It’s fine (set aside) | web/src/pages/settings/LibraryHealth.tsx:200-230 | none | web | todo |  |
| WEB-542 | Library health | Show all (more rows, up to 500) | web/src/pages/settings/LibraryHealth.tsx:173 | none | web | todo |  |
| WEB-543 | Settings, Library transcoding (LibraryTranscoding.tsx) | Turn on library transcoding (after the “before you turn this on” warning) / Turn off library transcoding (asks; running work carries on to the end or until cancelled) | web/src/pages/settings/LibraryTranscoding.tsx:68-97 | none | web | todo |  |
| WEB-544 | Library transcoding | Choose a library (select; each library has its own recipe) | web/src/pages/settings/LibraryTranscoding.tsx:123-125 | none | web | todo |  |
| WEB-545 | Library transcoding | custom recipe notice | web/src/pages/settings/LibraryTranscoding.tsx:160-180 | none | web | todo |  |
| WEB-546 | Library transcoding | What happens to the old file? (Keep the original, default; Replace the original (asks for password, deletes originals); Write it beside the original) | web/src/pages/settings/LibraryTranscoding.tsx:26-28,185-197 | none | web | todo |  |
| WEB-547 | Library transcoding | library switches: This library is read-only; Convert new files by themselves; Allow conversions in this library | web/src/pages/settings/LibraryTranscoding.tsx:200-208 | none | web | todo |  |
| WEB-548 | Library transcoding | disabled when not converting | web/src/pages/settings/LibraryTranscoding.tsx:232-259 | none | web | todo |  |
| WEB-549 | Library transcoding | How it runs on this server (limits on how work competes with viewers; Save changes) | web/src/pages/settings/LibraryTranscoding.tsx:110 | none | web | todo |  |
| WEB-550 | Settings, Module store (`/settings/modules?tab=…`; store pages in pages/settings/store/) | tabs Installed (default), Browse, Updates; PageHead “Add to what this server can do, keep it up to date…” | web/src/pages/settings/store/StoreHome.tsx:23-46 | none | web | todo |  |
| WEB-551 | Module store | search and filters (search box; Clear search and filters; result count) | web/src/pages/settings/store/ModuleStore.tsx:66-113 | none | web | todo |  |
| WEB-552 | Module store | aria labels “Remove {name}” | web/src/pages/settings/store/ModuleChoices.tsx:74-85 | none | web | todo |  |
| WEB-553 | Module store | Update all (when several updates are waiting) and Check for updates (retry on offline) | web/src/pages/settings/store/ModuleChoices.tsx:75-111 | none | web | todo |  |
| WEB-554 | Module store | Install from a file… (opens a dialog; choose an archive up to 512 MB; the upload is kept 30 minutes; shows what it finds and asks before installing) | web/src/pages/settings/store/InstallFromFile.tsx:57-122 | none | web | todo |  |
| WEB-555 | Module store page for one module (`/settings/modules/store/:id`) | Back to Module store; Use this fork (fork modules; asks first); Install or pick a version per version row (Install, Use this version); screenshots viewer (keyboard arrows); Third-party licences (opens a dialog) | web/src/pages/settings/store/ModulePage.tsx:47-313 | none | web | todo |  |
| WEB-556 | Module store | Override dialog (choose a module’s override; Cancel; confirm with the form submit; danger tone for risky choices) | web/src/pages/settings/store/OverrideDialog.tsx:76-77 | none | web | todo |  |
| WEB-557 | Module store | Module audit log (`/settings/modules/audit`): list of every change to the code that runs on this server; Refresh; Show more (up to a set maximum) | web/src/pages/settings/store/ModuleAudit.tsx:31-53 | none | web | todo |  |
| WEB-558 | Module store | Other stores (Custom modules; labelled In development) | web/src/pages/settings/store/OtherStores.tsx:26-38 | none | web | todo |  |
| WEB-559 | Module store | keep data prompt (choose whether a module’s data is kept when it is removed or replaced) | web/src/pages/settings/store/keepData.tsx | none | web | todo |  |
| WEB-560 | Settings, WittyDiagnoser (`/settings/diagnoser`; Diagnoser.tsx; the disk diagnoser | checks discs and drives, changes nothing): Pick a place (All places; Up; folder and drive list); pick a disc or folder to check; Cancel (while a check runs); Hide disc name and file names (switch); Try again on error | web/src/pages/settings/Diagnoser.tsx:64-261 | none | module WittyDisc | todo |  |
| WEB-561 | Diagnoser | Download the report (DownloadButton on the finished check) | web/src/pages/settings/Diagnoser.tsx:6 | none | module WittyDisc | todo |  |
| WEB-562 | Settings, Language and time zone (`/settings/language`) | interface language (each language shown in its own name); Original language for film and show titles (The original language, default; list of languages); time zone for this computer (list) | web/src/pages/settings/Language.tsx:38-53 | none | web | todo |  |
| WEB-563 | Settings, Legal (`/settings/legal`; also the public `/legal` page, LegalPublicPage) | read-only | web/src/pages/settings/Legal.tsx:105,139-175 | none | web | todo |  |
| WEB-564 | Settings, Open-source licences (`/settings/licenses`; Licenses.tsx) | list of components; Show licence / Hide licence per entry | web/src/pages/settings/Licenses.tsx:28 | none | web | todo |  |
| WEB-565 | Settings, Metadata folder (`/settings/metadata-folder`, also the Files tab of Repair; MetadataFolder.tsx) | tells where the folder is on the server | web/src/pages/settings/MetadataFolder.tsx:134-208 | none | web | todo |  |
| WEB-566 | Settings, Auto skip and content filters (`/settings/autoskip`; AutoSkip.tsx; for the signed-in profile) | Skipping: Skip intros, Skip recaps, Skip credits, Skip adverts, Skip previews, Skip other marked parts, Do as the video’s file says (switches; saved on change) | web/src/pages/settings/AutoSkip.tsx:19-41 | none | web | todo |  |
| WEB-567 | Auto skip, Content | What to do about marked parts (Play it; Warn me; Skip it, per category via choices) and Only when it is at least (Any strength; Moderate; Strong) | web/src/pages/settings/AutoSkip.tsx:48-70 | none | web | todo |  |
| WEB-568 | Settings, the transcode manager (The transcode managerSection; a connection to a transcode manager conversion server, in Library transcoding) | address and key; Test the connection; Save the connection; Forget the saved key; library mapping per library (asks each time: Try this address?, Save this address?) | web/src/pages/settings/the transcode managerSection.tsx:19-76 | none | web | todo |  |
| WEB-569 | Settings, What’s new (WhatsNewPref.tsx) | Show what’s new after updates (switch, under After updates) | web/src/pages/settings/WhatsNewPref.tsx:21-23 | none | web | todo |  |
| WEB-570 | Profiles, Limits for a parent (ParentLimits.tsx; dialog from Profiles for a profile with parental limits) | Save (Limits saved) and Cancel | web/src/pages/settings/ParentLimits.tsx:17-58 | none | web | todo |  |
| WEB-571 | Settings, Module settings (`/settings/module-settings`; ModuleSettings.tsx) | per module page: each setting as a switch, a choice list, a text field or a password field (Save, Clear for secrets; “Set by an administrator for the whole server” when a profile cannot change it); All module settings (link back); read-only info rows for some kinds | web/src/pages/settings/ModuleSettings.tsx:38-197 | none | module (owning module of each setting; generic page owned by web) | todo |  |
| WEB-572 | Settings, Pages (the page and menu editor, pages/PagesSettings.tsx, pages/PageEditor.tsx, pages/NavigationEditor.tsx, pages/LayoutsEditor.tsx, pages/Lists.tsx, pages/SectionTree.tsx, pages/Preview.tsx) | layout and view options belong to the layout sweep; named here only | web/src/pages/settings/pages/PagesSettings.tsx; web/src/pages/settings/pages/PageEditor.tsx; web/src/pages/settings/pages/NavigationEditor.tsx; web/src/pages/settings/pages/LayoutsEditor.tsx; web/src/pages/settings/pages/Lists.tsx; web/src/pages/settings/pages/Preview.tsx | none | web | todo |  |
| WEB-573 | Settings, Colours and looks (AppearanceSettings.tsx; EngineColours.tsx; ColourOverrides.tsx) | themes, colour overrides, personal colours; named here only, theme and layout options belong to the layout and theme sweep | web/src/pages/AppearanceSettings.tsx; web/src/pages/settings/EngineColours.tsx; web/src/pages/settings/ColourOverrides.tsx | none | web | todo |  |
| WEB-574 | Video library (`/library/:id`; pages/library/VideoLibrary.tsx; films, shows, anime and other video kinds) | shelves view with Continue watching and category shelves; Back to shelves (grid view); See all N (shelf link); Categories (administrators, in shelves mode: opens the category editor) | web/src/pages/library/VideoLibrary.tsx:68-87,219-225 | none | web | partial | WMS#1100 web `npm run test:screens`: library-films-desktop, library-films-as-a-list, library-films-phone |
| WEB-575 | Video library | desc toggle where offered | web/src/pages/library/VideoLibrary.tsx:29-35 | none | web | todo |  |
| WEB-576 | Video library | filters sheet listed below | web/src/pages/library/VideoLibrary.tsx:219; web/src/pages/library/Filters.tsx:55-63 | none | web | todo |  |
| WEB-577 | Video library | Saved views (chips; each view opens a saved set of filters) and Save this view (name, Pin it, Save; “It’s yours alone”) | web/src/pages/library/VideoLibrary.tsx:231; web/src/pages/library/Filters.tsx:84-92 | none | web | todo |  |
| WEB-578 | Video library | All titles (view=all link); Fix matches (administrators, with queue count; link to /fix-matches?library=); Scan (ScanButton, Scan now) | web/src/pages/library/VideoLibrary.tsx:222-226 | none | web | todo |  |
| WEB-579 | Video library | Select titles (administrators, grid view; checkboxes “Choose {name}”; Selected titles bar; Edit together; Clear) | web/src/pages/library/VideoLibrary.tsx:224,249-252,277-284 | none | web | todo |  |
| WEB-580 | Video library | only changed fields apply | web/src/pages/library/BulkEdit.tsx:51-68 | none | web | todo |  |
| WEB-581 | Bulk edit fields | Add genres; Take away genres; Add tags; Take away tags (plus other fields in the dialog); Change N (apply); Undo (after apply); Done | web/src/pages/library/BulkEdit.tsx:52-68 | none | web | todo |  |
| WEB-582 | Video library | administrators; made from the genres in the library | web/src/pages/library/CategoryEditor.tsx:34-56 | none | web | todo |  |
| WEB-583 | Video library | Nothing streams from these services (listing notice for a platform: Listed on) | web/src/pages/library/VideoLibrary.tsx:296-300 | none | module WittyTuner | todo |  |
| WEB-584 | Filters sheet (Library and brand pages) | filter names: Category, Studio, TV network, Type, On disc, Decade, Year, Age rating, Score, Picture, Audio language, Subtitles, Sound, Tag, Edition, Collection, Watched, Listed on, Words | web/src/pages/library/Filters.tsx:25-63; web/src/spec/specs/filters.ts | none | web | partial | WMS#1100 web `npm run test:screens`: library-films-filtered |
| WEB-585 | Brand page (`/brand/:kind/:name`; pages/library/BrandPage.tsx) | titles by a studio or network or other brand; sort (Title A to Z, default; Newest; Oldest; Recently added; Highest rated; Best quality); Back to library link | web/src/pages/library/BrandPage.tsx:24-88 | none | web | todo |  |
| WEB-586 | Library page, empty states | Check its folders (administrators, link to Libraries settings); Nothing matches (Try taking away a filter) | web/src/pages/library/VideoLibrary.tsx:270-273 | none | web | partial | WMS#1100 web `npm run test:screens`: library-empty |
| WEB-587 | Music library shell (`/library/:id` for a music library, pages/music/MusicShell.tsx) | tabs and side list by kind (Albums, Artists, Songs, Playlists, Music videos, Audiobooks/books where present); Show only chips (Show everything clears); Find in your library (search box) | web/src/pages/music/MusicShell.tsx:83-130 | none | web | partial | WMS#1100 web `npm run test:screens`: library-music, library-music-default-tab, library-music-artists-tab |
| WEB-588 | Music home (pages/music/MusicHome.tsx) | Jump back in (quick tiles: Liked songs; Most played; Played lately; Newest), Shuffle-all pill (Play newest first), Recently played, Made for you shelves; each shelf has its own see-all link | web/src/pages/music/MusicHome.tsx:39-94 | none | web | todo |  |
| WEB-589 | Music albums list | sort (Title; Artist; Newest; Recently added; Played lately and more per kind) with direction; artists sort (Name; Most albums); playlists sort (Name) | web/src/pages/music/MusicLibraryView.tsx:25-27,85-93 | none | web | todo |  |
| WEB-590 | Music song list (`MusicList` | All songs; Liked songs; Most played; Played lately; Newest): Shuffle (per list); sort (Title, Artist, Album, Year and more) | web/src/pages/music/MusicList.tsx:22-79 | none | web | todo |  |
| WEB-591 | Music album page (`/album/:lib`; pages/music/MusicAlbum.tsx) | Play, Shuffle {title}, Like all (heart toggle for every song), Play next, Add to queue (menu), per-song row menu and heart | web/src/pages/music/MusicAlbum.tsx:73-89 | none | web | partial | WMS#1100 web `npm run test:screens`: detail-album, detail-album-two-discs-tv |
| WEB-592 | Music artist page (`/artist/:lib`; pages/music/MusicArtist.tsx and ArtistPage.tsx) | Shuffle, Start a station from {title}, Show more / Show less (top songs), Albums and Singles and EPs shelves, Play, Shuffle (ArtistPage) | web/src/pages/music/MusicArtist.tsx:51-68; web/src/pages/music/ArtistPage.tsx:44-66 | none | web | partial | WMS#1100 web `npm run test:screens`: detail-artist, detail-artist-tv |
| WEB-593 | Music artist page | Sort albums (year and other orders) | web/src/pages/music/ArtistPage.tsx:76 | none | web | todo |  |
| WEB-594 | Song row menu (pages/music/parts.tsx TrackMenu) | Play next; Add to the queue; Like or unlike; Start a station; Add to a playlist | web/src/pages/music/parts.tsx:99-103 | none | web | todo |  |
| WEB-595 | Song row | Play this song (Play {title}); heart toggle (liked state); keyboard navigation between rows | web/src/pages/music/parts.tsx:77; web/src/pages/music/ui.tsx:176-192 | none | web | todo |  |
| WEB-596 | Music library libraries switch (library nav in the music shell; Libraries) | - | web/src/pages/music/parts.tsx:122 | none | web | todo |  |
| WEB-597 | Music search (`/search` with a music library in scope; pages/music/MusicSearch.tsx) | read-only results | web/src/pages/music/MusicSearch.tsx:66-67 | none | web | todo |  |
| WEB-598 | Music videos (pages/music/MusicVideos.tsx) | Find a music video (search); Music videos shelf (see all, `?tab=videos`) | web/src/pages/music/MusicVideos.tsx:58-88 | none | web | todo |  |
| WEB-599 | Music video links (pages/music/SongVideo.tsx | edit rights only for administrators or those allowed (links.canEdit) | web/src/pages/music/SongVideo.tsx:41-132 | none | web | todo |  |
| WEB-600 | Lyrics in a music video (pages/music/VideoLyrics.tsx) | Show or hide lyrics; each line jumps to its time; Timing: Sooner and Later (250 ms steps) and Reset | web/src/pages/music/VideoLyrics.tsx:50-78 | none | web | todo |  |
| WEB-601 | Cover flow (pages/music/CoverFlow.tsx; the covers carousel) | Left and right step buttons; click or drag a cover to open it; keyboard steps | web/src/pages/music/CoverFlow.tsx:29-57 | none | web | todo |  |
| WEB-602 | Music header and actions (pages/music/Header.tsx, ui.tsx) | Play or Pause (per album, artist and tile); scroll back and scroll on for shelves | web/src/pages/music/ui.tsx:66-81; web/src/pages/music/Header.tsx:18-21 | none | web | todo |  |
| WEB-603 | Creator videos library (`/library/:id` for a creator-videos library; pages/creators/ChannelsLibrary.tsx) | tab names listed; View tabs | web/src/pages/creators/ChannelsLibrary.tsx:27-68 | none | web | todo |  |
| WEB-604 | Creator videos library | Search this library (box and Search button) | web/src/pages/creators/ChannelsLibrary.tsx:64-65 | none | web | todo |  |
| WEB-605 | Creator videos library | Show more (paged video grid) and channel tiles (open a channel) | web/src/pages/creators/parts.tsx:83 | none | web | todo |  |
| WEB-606 | Channel details dialog (Channel details; per channel) | - | web/src/pages/creators/ChannelsLibrary.tsx:234 | none | web | todo |  |
| WEB-607 | Channel subscribe button (Subscribe / Subscribed; aria-pressed toggle) | needs a signed-in profile | web/src/pages/creators/parts.tsx:111 | none | web | todo |  |
| WEB-608 | Shorts library (`/library/:id` for a shorts library; pages/creators/ShortsLibrary.tsx) | tabs For You, Following, Liked, Creators; Creators list (open a creator); Reshuffle (rebuild the For You feed); Nothing here yet / No creators yet empty states | web/src/pages/creators/ShortsLibrary.tsx:28-182 | none | web | todo |  |
| WEB-609 | Watch page for a creator video (`/watch/:id`; pages/creators/WatchPage.tsx) | Share (opens share dialog, signed-in profiles that may post); Theatre mode (toggle); Edit (administrators, opens Edit details); Show more / Show less (description); Source link; Up next panel | web/src/pages/creators/WatchPage.tsx:54-109 | none | web | todo |  |
| WEB-610 | Watch page | Rate this video (like and dislike toggles; disabled without rights) | web/src/pages/creators/parts.tsx:96-98 | none | web | todo |  |
| WEB-611 | Watch page | administrators | web/src/pages/creators/parts.tsx:200 | none | web | todo |  |
| WEB-612 | Watch page comments | comments from the server, imported comments are read-only | web/src/pages/creators/parts.tsx:145-168 | none | web | todo |  |
| WEB-613 | First-time setup (`/setup/...`; pages/setup/; step order from setup/plan.ts; admins only, before any account exists; setup code asked when needed) | Welcome (Get started; Advanced setup; Restore a backup (Setup code, then RestoreFlow); What your server does list) | web/src/pages/setup/Welcome.tsx:12-66; web/src/pages/setup/plan.ts:60-104 | none | web | partial | web/src/app/setup/Setup.tsx (Get started and Restore a backup; no Advanced setup or list of what the server does yet) |
| WEB-614 | Setup, Language and time zone (Locale.tsx; Locale step) | Language (interface); Disc menus and sound tracks (The original language or a list); Time zone (this device’s zone shown) | web/src/pages/setup/Locale.tsx:33-79 | none | web | todo |  |
| WEB-615 | Setup, Account (Account.tsx) | validation messages | web/src/pages/setup/Account.tsx:19-76 | none | web | todo |  |
| WEB-616 | Setup, Storage (Storage.tsx; Where data is kept) | Keep it here (Choose again on a failed move; Moving… while moving; Nothing needs moving) | web/src/pages/setup/Storage.tsx:23-47 | none | web | todo |  |
| WEB-617 | Setup, Server name (ServerName.tsx) | name shown in every app (maximum 40 characters; Hard to read warning for poor colour contrast); Continue | web/src/pages/setup/ServerName.tsx:56-69 | none | web | todo |  |
| WEB-618 | Setup, People (People.tsx) | per profile kind (adults, kids, guests): Free to choose a look or a required look; Free to choose a theme or a required theme | web/src/pages/setup/People.tsx:48-61 | none | web | todo |  |
| WEB-619 | Setup, Modules (Modules.tsx) | Recommended and other modules offered; tick to install; Install progress and announcements; update checks and automatic install choices (saved as moduleUpdateCheck and moduleAutoInstall) | web/src/pages/setup/Modules.tsx:58-104 | none | web | todo |  |
| WEB-620 | Setup, Media (Media.tsx; Add your media) | pick a kind of media then its folder; Libraries you’ve made (list); library grouping (combine or separate); Save posters and details beside your media (tick, saved as saveMetadata); Continue; Scanning has started note | web/src/pages/setup/Media.tsx:26-38 | none | web | todo |  |
| WEB-621 | Setup, TV (Live TV step; drawn by WittyTuner when in use) | - | web/src/pages/setup/plan.ts (tv step) | none | module WittyTuner | todo |  |
| WEB-622 | Setup, Games (drawn by WittyPlay when in use) | - | web/src/pages/setup/plan.ts (games step) | none | module WittyPlay | todo |  |
| WEB-623 | Setup, Discs (Discs.tsx; DVDs and Blu-rays) | When a disc starts (Show the disc’s menu, or Play the movie straight away); Disc animation (tick); Continue | web/src/pages/setup/Discs.tsx:17-29 | none | module WittyDVD | done | wittydvd tests::the_setup_step_reads_and_saves_how_dvds_start; ::the_setup_step_is_offered_and_saves_on_the_host; ::the_disc_animation_setting_goes_into_every_play_address (extends.setup step `discs`, view views/disc-setup; dvdStart and insertFx) |
| WEB-624 | Setup, Details (Details.tsx; posters and details sources) | TVmaze, Wikidata and Wikipedia, AniList (no key); The Movie Database (TMDB) key and TheTVDB key (with Test and Save, see Metadata); libretro (game pictures) | web/src/pages/setup/Details.tsx:17-29 | none | web | todo |  |
| WEB-625 | Setup, Logos (Logos.tsx) | I understand: download the logos; Stop and remove; Not now (consent for logo pictures) | web/src/pages/setup/Logos.tsx:24-42 | none | web | todo |  |
| WEB-626 | Setup, Music (karaoke and lyrics; Advanced.tsx Lyrics and artists, Karaoke voices) | lyrics and artists sources options | web/src/pages/setup/Advanced.tsx:38-42 | none | web | todo |  |
| WEB-627 | Setup, Karaoke (Advanced.tsx Karaoke voices) | - | web/src/pages/setup/Advanced.tsx:42 | none | web | todo |  |
| WEB-628 | Setup, Listings (Listings.tsx; TV listings key) | paste the TMDB key (checked), Tick all four statements, Continue | web/src/pages/setup/Listings.tsx:38-62 | none | web | todo |  |
| WEB-629 | Setup, Look (Look.tsx; WittyTV look for TV) | look and theme choices with a live preview by device | web/src/pages/setup/Look.tsx:73-100 | none | web | todo |  |
| WEB-630 | Setup, Colours (drawn in Look, Customize dialog) | - | web/src/pages/setup/parts.tsx:71-74 | none | web | todo |  |
| WEB-631 | Setup, TV guide (drawn by WittyTuner when in use) | - | web/src/pages/setup/plan.ts (tvguide step) | none | module WittyTuner | todo |  |
| WEB-632 | Setup, Network (HomeNetwork.tsx; port, Find this server automatically (switch, saved as lanDiscovery)) | - | web/src/pages/setup/HomeNetwork.tsx:25-35 | none | web | todo |  |
| WEB-633 | Setup, Remote (remote access; Advanced.tsx and Done.tsx; TurnOnAway) | - | web/src/pages/setup/Done.tsx:56 | none | web | todo |  |
| WEB-634 | Setup, Two-step sign-in (TwoStep.tsx; Set up two-step sign-in; Save these recovery codes; I’ve saved them) | - | web/src/pages/setup/TwoStep.tsx:29-43 | none | web | partial | checked in the browser: Your account sets it up with a QR code and shows the recovery codes once; setup offers it later |
| WEB-635 | Setup, Done (Done.tsx; You’re all set) | Connect a device (dialog; pairs another device), Turn on away (TurnOnAway), Address copied, What you chose summary | web/src/pages/setup/Done.tsx:56-119 | none | web | todo |  |
| WEB-636 | Setup, Back and Continue on each step (StepActions; Customize dialog; Done) | - | web/src/pages/setup/parts.tsx:40-74 | none | web | todo |  |
| WEB-637 | Post-update setup (`/setup/update`; PostUpdate.tsx; admins only after an update) | found-version list; Update (module), Remove, Keep off for now per module; Finish setup (Setup is finished) | web/src/pages/setup/PostUpdate.tsx:80-136 | none | web | todo |  |
| WEB-638 | Setup, Customize (per-step Customize dialog) | - | web/src/pages/setup/parts.tsx:71-74 | none | web | todo |  |
| WEB-639 | Live TV guide (`/tv`; pages/tv/GuidePage.tsx) | Half an hour earlier and later; Now (jump to now); time and channel grid; Help (dialog, tv mode); shortcuts toggle (tv mode); bar more menu (expand/collapse) | web/src/pages/tv/GuidePage.tsx:742-811 | none | module WittyTuner | todo |  |
| WEB-640 | Live TV guide | programme info (More info dialog: details, record, add to a set; or a read-only message when details are gone) | web/src/pages/tv/MoreInfo.tsx:43-57 | none | module WittyTuner | todo |  |
| WEB-641 | Live TV guide | record a programme (Record options: once, a series rule; set up a recording) and reminders (reminders.tsx) | web/src/pages/tv/RecordOptions.tsx; web/src/pages/tv/reminders.tsx | none | module WittyTuner | todo |  |
| WEB-642 | Live TV | Search panel (search programmes and titles) and mini guide | web/src/pages/tv/SearchPanel.tsx; web/src/pages/tv/MiniGuide.tsx | none | module WittyTuner | todo |  |
| WEB-643 | Live TV | Recordings page (`/tv/recordings`; RecordingsPage.tsx): status (Scheduled; Recording now; done; failed) per recording; More info; Remove (keep or delete the file: remove(r, false)); Edit a rule; Stop recording (rule removal); administrators: delete the file | web/src/pages/tv/RecordingsPage.tsx:18-104 | none | module WittyTuner | todo |  |
| WEB-644 | Live TV | Channels (`/tv/channels/...`; ChannelsPage.tsx): Your channels (count on the air; Delete {name}); Add with one click (suggestions grouped by TV networks, Decades, genres; Add) | web/src/pages/tv/ChannelsPage.tsx:39-121 | none | module WittyTuner | todo |  |
| WEB-645 | Live TV | Channel editor (ChannelEditor.tsx), logo bug editor (LogoBugEditor.tsx), clone a station (CloneStation.tsx), bumpers and up-next fields, ad fields (the editor dialogs opened from channels) | web/src/pages/tv/ChannelEditor.tsx; web/src/pages/tv/LogoBugEditor.tsx; web/src/pages/tv/CloneStation.tsx; web/src/pages/tv/BumperEditor.tsx; web/src/pages/tv/AdFields.tsx; web/src/pages/tv/UpNextFields.tsx | none | module WittyTuner | todo |  |
| WEB-646 | Live TV | Sets (`/tv/sets/...`; SetsPage.tsx): set list with More info, Move up and Move down (data-move), Delete set (editable sets); set form: Save (Saving…), Delete (new vs existing sets) | web/src/pages/tv/SetsPage.tsx:108-227 | none | module WittyTuner | todo |  |
| WEB-647 | Live TV | Settings (`/tv/settings`; TvSettings.tsx): Channels from your library; Commercials on new channels; Tuners and IPTV; Theme (Classic default, or theme list); Options | web/src/pages/tv/TvSettings.tsx:65-200 | none | module WittyTuner | todo |  |
| WEB-648 | Live TV player (`/tv/watch/:key`; pages/tv/TvPlayer.tsx) | Channel up and Channel down (zap); Play (when a click is needed); Player settings (background play choice); Up next and alternate channel links (watch the other copy) | web/src/pages/tv/TvPlayer.tsx:481-520 | none | module WittyTuner | todo |  |
| WEB-649 | Live TV, look and themes | layout and theme options belong to the layout sweep; named here only | web/src/pages/tv/WittyTvLookPrompt.tsx:87; web/src/pages/tv/LookPanel.tsx | none | module WittyTuner | todo |  |
| WEB-650 | Share dialog (components/ShareDialog.tsx; Share “{title}”) | link copied toast; administrators and adults per the sharing setting | web/src/components/ShareDialog.tsx:21-43 | none | web | todo |  |
| WEB-651 | Save to a collection (components/SaveToCollection.tsx; Save button and Save to dialog) | needs a signed-in profile that may post | web/src/components/SaveToCollection.tsx:15-72 | none | web | todo |  |
| WEB-652 | Where to watch (components/WhereToWatch.tsx) | read-only; region picker when services are on | web/src/components/WhereToWatch.tsx:27-57 | none | web | todo |  |
| WEB-653 | Find intros and credits (components/FindIntros.tsx; per show) | server listens for the start and end of episodes and marks the stretch | web/src/components/FindIntros.tsx:20-57 | none | web | todo |  |
| WEB-654 | Scan control (components/ScanControl.tsx; per library) | Scan (incremental) and Full rescan; progress text (Scanning, Sorting, Listing, Finding out about what’s new) | web/src/components/ScanControl.tsx:22-90 | none | web | todo |  |
| WEB-655 | Add a library (components/AddLibrary.tsx; Add library dialog or setup panel) | pick a kind of media, name it, choose its folder (ChooseFolderButton, FolderPicker), Grouping choice (Combine into one library; New folders become libraries of their own); Add | web/src/components/AddLibrary.tsx:74-314; web/src/components/FolderPicker.tsx:22 | none | web | todo |  |
| WEB-656 | Artwork picker (components/ArtworkPicker.tsx; Change poster, backdrop, banner, title logo) | choose from pictures found, or upload; Apply; Close | web/src/components/ArtworkPicker.tsx:42 | none | web | todo |  |
| WEB-657 | Library header (components/LibraryHeader.tsx) | sort (choice buttons per library kind), sort direction toggle, More for {name} menu on phones (RowSheet) | web/src/components/LibraryHeader.tsx:43-75 | none | web | partial | WMS#1100 web `npm run test:screens`: library-films-desktop, library-films-phone |
| WEB-658 | Connect a device (components/ConnectDevice.tsx; Connect a device) | show the pairing code and PIN for a TV or device; Copy; Connect a device as you? (asks; administrator only); Show the code; Turn on away (TurnOnAway: confirm remote reach) | web/src/components/ConnectDevice.tsx:26-167 | none | web | todo |  |
| WEB-659 | Pair a device (components/PairDevice.tsx; `/pair`) | shows a PIN and countdown to change; enter the code on the TV | web/src/components/PairDevice.tsx:31-121 | none | web | todo |  |
| WEB-660 | Connect to a server (components/ConnectServer.tsx; `/connect` flow in the apps) | Connect; Cancel; check the address answers as WittyMediaServer | web/src/components/ConnectServer.tsx:20-47 | none | web | todo |  |
| WEB-661 | Title edit panel (components/edit/EditDetails.tsx; Edit details) | administrators | web/src/components/edit/EditDetails.tsx:100-138 | none | web | todo |  |
| WEB-662 | Title edit | Match panel (components/edit/MatchPanel.tsx; Choose the match): search results with confidence (Very likely; Likely; Not sure), why this match, Matched with {title} | web/src/components/edit/MatchPanel.tsx:15-84 | none | web | todo |  |
| WEB-663 | Title edit | Refresh details dialog (components/edit/RefreshDialog.tsx; Refresh details): Undo, Done, Close | web/src/components/edit/RefreshDialog.tsx:36-44 | none | web | todo |  |
| WEB-664 | Title edit | Title art picker (components/edit/TitleArtPicker.tsx) and logo chooser (components/edit/LogoChooser.tsx; Change logo, Change the logo of {name}, Forget the logo) | web/src/components/edit/TitleArtPicker.tsx:17-21; web/src/components/edit/LogoChooser.tsx:31-80 | none | web | todo |  |
| WEB-665 | Title edit | Skip times / markers (components/edit/MarkersEditor.tsx: intro, credits, recap and commercial marks; Pick in player; Save) | web/src/components/edit/MarkersEditor.tsx:35-59 | none | web | todo |  |
| WEB-666 | Title extras (components/edit/TitleExtras.tsx) | read-only sections | web/src/components/edit/TitleExtras.tsx:66-89 | none | web | todo |  |
| WEB-667 | Update banner (components/UpdateBanner.tsx) | WittyMediaServer version available; How to update (Docker) or What’s new; Remind me later | web/src/components/UpdateBanner.tsx:73-77 | none | web | todo |  |
| WEB-668 | Page not found and unreachable server (components/PageNotFound.tsx, components/Unreachable.tsx) | “There’s no page here”; server unreachable message | web/src/components/PageNotFound.tsx:9-10; web/src/components/Unreachable.tsx:14 | none | web | todo |  |

### Not sure

- remote/ (PlayOn, WatchParty, PartyPanel, DeviceRemote, RemoteHost) and tvmode/ (TvFrame, Libraries, More, Search, You, OnAComputer) were not read in full, so their pages and actions have no rows yet.
- audio/ (player, NowPlaying, Karaoke) and canvas/ are player and drawing code rather than pages; no rows were written for them.
- The modules folder has no WittyTV directory. Live TV rows use owner module WittyTuner, as the brief says.
- Module store and module settings pages (settings/store/, settings/ModuleSettings) are generic web UI with owner web; each module's own setting rows belong to that module.
- Setup steps TV, Games, Discs and TV guide are drawn by modules when they are in use; owners are set to module WittyTuner, WittyPlay or WittyDVD, and the rest are web.
- Owner of the library transcoding engine (encoder and recipes) is not clear from the web pages; set to web.
- Owner of creator-video, shorts, music video and music library pages is assumed web, since they are not listed as module areas in the brief.
- Go test column: web .test.mjs files found next to settings/store/ and tv/ code were not matched to individual rows; most rows say none and should be checked.
- Layout editor, page editor, themes and colour pages are named as rows only; the layout and theme sweep covers their options.
- Some rows list Settings menu entries and address paths from the menu table; the exact paths of Library transcoding and module pages were not all verified in the router.

## Beyond Go

What the Rust server offers that 0.9's Go never did. Each owner lists here what they are building, with an ID like `WEB-B001`; the counts sit beside the parity numbers in [PARITY.md](../PARITY.md).

None listed yet.
