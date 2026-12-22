# What is left of the server's parity rows

Checked 2026-12-22 against branch `parity-h4` (from `testing` at 0b370dd8a). Later commits on `testing` (#1314 to #1318) are not counted.
Rows owned by web, the apps, a module or a service are not here. Nothing was built or run; 'done' means the code and a test are in a repository.

**How far each file was checked.** Every row that was partial, todo or 'server draws it' was looked at in the code. Of the rows already marked done, only those that name no test, a test that no longer exists, or say there is none were checked; the other done rows were taken at their word.
Module repositories were read from the copies on the build machine.

| File | done | partial | todo | dropped |
|---|---:|---:|---:|---:|
| client-pages | 75 | 8 | 0 | 0 |
| layouts | 134 | 2 | 0 | 4 |
| library | 251 | 15 | 7 | 0 |
| routes-1 | 122 | 6 | 0 | 1 |
| routes-2 | 180 | 3 | 0 | 0 |
| routes-3 | 169 | 1 | 1 | 0 |
| routes-4 | 225 | 8 | 0 | 1 |
| settings | 211 | 8 | 0 | 6 |
| system | 281 | 3 | 0 | 0 |
| built-in-modules | 61 | 0 | 0 | 0 |
| discs-player | 1 | 0 | 0 | 0 |
| modules-sdk | 1 | 0 | 0 | 0 |
| playing | 144 | 0 | 0 | 0 |
| **All** | 1855 | 54 | 8 | 12 |

## First run, sign-in, accounts and looks (8)

- CSP-003 (partial, client-pages): looks pages (you/looks, admin/looks): no test
- CSP-014 (partial, client-pages): theme import on the looks pages: no test
- CSP-015 (partial, client-pages): looks for a profile or everyone: no test
- CSP-024 (partial, client-pages): personal colours page: no test
- CSP-049 (partial, client-pages): theme maker page: no test
- CSP-060 (partial, client-pages): personal colour picker: no test
- CSP-066 (partial, client-pages): personal theme colours: no test
- CSP-053 (partial, client-pages): no server page for layout (screen page) settings

## Libraries and scanning (3)

- RT2-004 (partial, routes-2): create library: a games library's console cannot be chosen
- RT2-007 (partial, routes-2): change library: no games console
- CLI-216 (partial, library): 'library couldn't answer' state: no test

## Browsing, title pages and search (19)

- LAY-108 (partial, layouts): games page rows (stock source `games`: written, not landed)
- LAY-112 (partial, layouts): games page (same)
- RT3-197 (partial, routes-3): stock games page rows (same)
- RT4-271 (partial, routes-4): stock games page rows (same)
- RT4-276 (partial, routes-4): `network` source (stock source `brands`: written, not landed)
- CLI-236 (todo, library): studio/network logos (`brands`: written, not landed)
- RT3-010 (todo, routes-3): store pictures route (written, not landed)
- RT4-019 (partial, routes-4): search groups games, karaoke, radio, channels
- CLI-272 (partial, library): no crumb trail; Go to show/library untested
- CLI-281 (todo, library): facts table (`facts`: written, not landed)
- CLI-286 (todo, library): item page notes (`notes`: written, not landed)
- CLI-297 (todo, library): scene pictures (`scenes`: written, not landed)
- CLI-298 (todo, library): task progress card on a title (`itemTask`: written, not landed)
- CLI-430 (partial, library): artist page shows no looked-up biography
- CLI-442 (todo, library): no cover browsing
- CLI-478 (todo, library): no Play all button (`queue.play`: written, not landed)
- CLI-190 (partial, library): newer-server notice: no test with a newer version on offer
- CLI-191 (partial, library): newer-server notice for admins: same
- RT1-163 (partial, routes-1): item picture at a width: no test

## Playing and disc titles (21)

- RT1-140 (partial, routes-1): setPlaybackRate: no test
- RT1-143 (partial, routes-1): getPlaybackWork: no test
- RT1-106 (partial, routes-1): disc check answers 'no module' for every disc: module host lacks the disc-check extension point (NoCheckers)
- CLI-273 (partial, library): disc page on title page: no server test of module sections
- CLI-274 (partial, library): same
- CLI-275 (partial, library): same
- CLI-276 (partial, library): same
- CLI-277 (partial, library): same
- CLI-278 (partial, library): same
- CLI-279 (partial, library): same
- CLI-311 (partial, library): same
- CLI-312 (partial, library): same
- SET-084 (partial, settings): menuLanguage: no test of the track choice; value not passed to disc modules
- RT4-189 (partial, routes-4): as SET-084
- SET-097 (partial, settings): server `bdjEnabled` does nothing (module has `bdj`)
- SET-098 (partial, settings): server `dvdRegion` does nothing (module has its own)
- SET-099 (partial, settings): server `blurayRegion` does nothing (module has `region`)
- SET-100 (partial, settings): server `dvdParental` does nothing
- SET-101 (partial, settings): server `blurayAge` does nothing (module has `age`)
- SET-102 (partial, settings): server `discCountry` does nothing
- RT4-201 (partial, routes-4): as SET-102

## Books, comics, radio and TV guide (3)

- RT1-153 (partial, routes-1): reader: direction untested; DjVu/PDF not run
- RT1-166 (partial, routes-1): reader pages: DjVu not run
- CLI-263 (partial, library): guide row height choice (WittyTV)

## Modules and the store (4)

- RT4-015 (partial, routes-4): a module's own settings page is not put in the settings places
- SYS-264 (partial, system): no override for unsigned/untrusted-key/weak-sandbox packages (needs the owner's decision)
- SYS-269 (partial, system): catalogue pictures (format 7; store pictures route written, not landed)
- SYS-275 (partial, system): sandbox: Windows has no file/network box, FreeBSD no jail

## Statistics, licences and commands (4)

- RT4-072 (partial, routes-4): game sessions never counted
- RT4-075 (partial, routes-4): same
- RT2-037 (partial, routes-2): 13 packages have no licence text
- SET-272 (partial, settings): `disc`/`dvd`/`bluray`/`cd` commands don't point at the modules

## Also open, not parity rows

- The running server has no module-backed disc checker (see RT1-106).
- Module rows waiting on a server ability (not re-checked here): CTV-008 (a module isn't told the person's time zone and clock), CTV-039 (trailers and where to watch aren't given to a module), LIB-082, DSC-024 (may be settled by #1315), STA-044.
- INK-028 to INK-034 and INK-039 say the server doesn't answer the `books` source; it does (crates/wms-library-screens/src/sources.rs), so those module rows need a new look.
- GO-UNMATCHED.md: 4 entries open (store pictures, `service`, `service.busy`, the `server.started` event); of the planned ones, the games library console.
- Written but not landed with no row of its own found here: timed bookmarks, local module store, the health modules section, `Module.exportsData`, the check-artwork task, the edit-details admin page.
- GO-REMOVAL.md, checks required before a build is published: GATE-001 to GATE-025 are all still `todo`; no build is published while one is open.
