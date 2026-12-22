# After an update

A new **minor** version of the server (0.10 → 0.11) can leave modules behind that were made for the older one. They
don't run on it. So the first time the server starts on a new minor version, only administrators can use it until each of
those modules has had its choice. A patch (0.11.0 → 0.11.1) never asks for this, a new server doesn't either, and when
every module that is on fits the new version nobody notices anything.

## How the server knows

It keeps the version that last served everyone (`lastRunVersion`), and while something waits the version it came from
(`postUpdateFrom`), so a restart keeps waiting. A module needs a choice when it is on and its package isn't made for this
server, or its makers took its version back. It ends by itself with the last choice, wherever that was made: on the page,
in the module store, by a module that updates itself, or in a terminal. Administrators get a notification.

The rules are in `crates/wms-modules/src/after_update.rs`.

## What an administrator sees

The web app opens **Finish the update** (`admin/after-update`), a page the server draws, so every app has the same one:

| The module | What can be done |
|---|---|
| There is a version for this server | **Update to** it · Remove |
| There is none yet | **Keep it off for now** · Remove |
| Its makers took its version back | **Update to** the one that replaces it, if there is one · Remove |
| Its store can't be reached | Look for updates again · **Keep it off for now** · Remove |
| The update asks for more than was agreed to | It waits in Modules until that is agreed to · Remove |

Removing keeps the module's settings and what it saved. A library that needs the module doesn't stop it here: the library
stays as it is, and carries on once the module is installed again. A module that is kept off keeps everything too, and
asks again once there is a version for this server.

## What everyone else sees

The web app says that an administrator needs to finish, asks again every 15 seconds, and carries on once it's done.
**Sign in as someone else** is there for an administrator on the same device. For apps: `getServer` has `afterUpdate`,
and everything but the public operations, `/me` and `/sessions` answers 503 with the code `after_update`.

## A module that breaks later

A version that is taken back later doesn't lock anyone out. The page lists it all the same.

## In a terminal

An administrator who can't reach the web app does the same on the server's own computer, with the server stopped:

```
wittymediaserver setup --post-update                     says whether something waits, and lists every module that needs a choice
wittymediaserver setup --post-update --update <module>   installs the version made for this server (goes online)
wittymediaserver setup --post-update --remove <module>   removes it, and keeps its settings and saved data
wittymediaserver setup --post-update --remove-all        removes every module that needs a choice, and keeps their data
wittymediaserver setup --post-update --finish            looks at the stores again, and says what is left
```

`--data <dir>` names another data folder. Nobody can be asked there, so a module whose new version can't do without more
than was agreed to is off until an administrator turns it on. `wittymediaserver doctor reinstall <module>` installs a
damaged module again in the same way.

---

<sub>WittyMediaServer documentation</sub>
