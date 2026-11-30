# Post-update setup

After the server starts on a new **minor** version for the first time (0.8 → 0.9, 0.9 → 0.10), an administrator
finishes a short setup before anyone else can use it. A patch update (0.9.0 → 0.9.1) never runs it, and a fresh
install has [first run](FIRST-TIME-SETUP.md) instead, never both.

## How the server knows

The server keeps the version it last ran as the setting `lastRunVersion`. When the version it runs now has a newer
minor, it waits for post-update setup (the setting `postUpdateFrom` holds the version it came from, so a restart
keeps waiting). A server that never wrote `lastRunVersion` ran before 0.9, where this began, so on 0.9 or later it
waits too. First run records the version it finished on. A build with no version ("dev") never waits.

## What an administrator sees

Signing in in a web browser opens `/setup/update`, one card with the server's name:

1. **Modules** (can't be skipped). Every installed module the server won't run, with what can be done:

   | Situation | The row says | Buttons |
   |---|---|---|
   | A version for this server is in the catalogue | Made for an older version. {version} is ready for this one. | **Update** · Remove |
   | No version for this server yet | There's no version of {name} for this server yet. | **Remove** · Keep it off for now |
   | Withdrawn for security, with a replacement | The publisher withdrew this version because of a security problem. | **Switch to {version}** · Remove |
   | Refused (signature or publisher rules) | The refusal, in plain words | **Remove** · Keep it off for now |
   | The catalogue can't be reached | Can't check for updates right now. | Try again · **Remove** · Keep it off for now |

   **Update all** updates every module that has an update. Remove keeps the module's settings and saved data, and
   every row says so. A library that needs the module doesn't stop Remove here, because the admin can't reach
   Libraries until setup is done: the library is kept with everything in it, waits for the module, and carries on once
   it is installed again; the step says which libraries it kept. A module another module is built on waits for that
   one to be removed first. **Keep it off for now**, for a module with nothing to update it to, leaves it installed and
   turned off with everything it keeps, and it no longer holds setup up; the row says so. Once a version for this
   server is out it needs a choice again, and the banner for administrators opens this step on its own to update
   it. Continue stays off, and says how many modules still need a choice, until none do. When nothing
   needs a choice the step says "All your modules are ready for this version" and moves on by itself. The step reads
   the module catalogue when it opens on a look over 5 minutes old ("Looking for versions made for this server…"), and
   again when Continue is pressed, so a version published meanwhile shows as Update; one found then for a module kept
   off keeps the step open, with Update on it. It says when the server last looked, with **Check again**.
2. **What's new** (optional). Cards about the release, from `docs/whatsnew/<minor>.json` ([whatsnew/README.md](whatsnew/README.md)),
   with **Don't show what's new after updates**, a switch that is each administrator's own. It is also in
   Settings, About, under "After updates". Done and Skip both finish.

Finishing records the version, writes one audit entry ("Post-update setup finished by Willow: updated 2 modules,
removed 1") and tells every administrator "{server} is ready on {version}".

## What everyone else sees

Until it is finished every app route answers 503 `post_update_required` ([CLIENT-API.md](CLIENT-API.md#post-update-setup)).
The web shows a page of its own: "{server} was just updated. An admin needs to finish setting it up before you can
use it." It asks the server every 15 seconds and carries on where the person was once it is done. **Check again**
asks at once; it comes first, so on a TV the remote starts on it. **Sign in as someone else** is there so an
administrator can sign in on the same device. The apps show the same page.

## A module that breaks later

After setup, a module that stops fitting (a later withdrawal, an old version installed from a file) doesn't lock
anyone out again. Administrators see a banner on Home and in Settings, "1 module needs your choice", whose **Choose**
opens the same Modules step on its own at `/setup/modules`. Nobody else sees it.

## In a terminal

An admin who can't reach the web page can do the same on the machine that runs the server, with the server stopped:

```
wittymediaserver setup --post-update                 says whether setup waits, and lists every module that needs a choice
wittymediaserver setup --post-update --update <module>   installs the version made for this server (goes online)
wittymediaserver setup --post-update --remove <module>   removes it, keeping its settings and saved data
wittymediaserver setup --post-update --remove-all        removes every module that needs a choice, keeping their data
wittymediaserver setup --post-update --finish            finishes once no module needs a choice
```

`-data <dir>` names another data folder. The audit entry says it was finished by "an admin at the server's computer".

## Which modules need a choice

The module loader decides which modules the server won't run (`internal/modules`): it takes module API 6 only, made
for this server's series. Post-update setup only asks it through a small interface in
`internal/server/post_update.go` (`moduleFit`): the modules that need a choice, and the version of a module that is
installed. It reads them from the module manager's report: a module the loader turned off because it was made for an
older server (its status carries `needsUpdate`), or one whose version in use was withdrawn.

## Tests

- `cmd/wittymediaserver/setup_cmd_test.go`: the terminal command looks, then finishes.
- `internal/server/post_update_test.go`: a minor update waits and a patch doesn't, the 503 and what still answers,
  finishing needs every module, the What's new switch is each admin's own, an offline server finishes by removing.
- `web/src/pages/setup/postUpdateModel.test.mjs`: the words and the buttons for each situation.
- `web/scripts/test-post-update.mjs`: the whole flow in a headless browser, against a stand-in for the server, and the
  admins' banner for a module that breaks later.
- `web/scripts/test-standalone.mjs`: the setup page and the waiting page are one centred card at every size and in TV mode.

---

<sub>WittyMediaServer documentation</sub>
