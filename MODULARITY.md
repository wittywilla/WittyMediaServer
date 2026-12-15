# Modules own their code

This is the next major project plan, as of 2026-12-09, for every repository. It applies to all work from now on.

## The rule

In this repository: move module-only code out of the server, and build the general host API, extension points and shared-feature registry that modules use instead.

A module carries everything it needs: its UI, its APIs, its data, its background work and its settings. The server
gives modules a small, general host API (storage, the library, playback, the job runner, settings, the web shell). It
holds **nothing that only one module uses**. A module that only works because the server has its features built in
isn't modular, and that defeats the purpose: a module-store update should be all it takes to change or fix a module.

When you add to a module's feature:

1. Put it in the module's repository.
2. If the module needs something from the server, add a **general** host API that any module could use, never a
   feature for that one module.
3. If the feature already lives in the server, move it to the module. Don't copy it: move it, and delete the
   server's version (no backwards compatibility in alpha).

## Open to anyone, and the same for everyone

The module system has to be wide enough and consistent enough for **anyone** to build a module, not only us. Today
that's hard: too much depends on modules that are built into the server, and each of our modules plugs in its own
way.

- **One way in.** Every module, ours or someone else's, uses the same public module API and the same manifest. No
  module gets private hooks, special cases or a code path of its own in the server.
- **Extension points.** The host offers named places a module can add to: menus and menu items, navigation and
  pages, settings sections, item actions, home rows, player controls, background jobs and API routes. Adding a
  place a module needs means adding a general extension point, documented for everyone.
- **Shared features.** A module can offer a feature through the host for other modules to use (for example a
  channel guide, a picture-in-picture player, a credits finder), with a declared name and version, and can depend
  on another module's feature. Shared features go through the host's registry, never through one module importing
  another's insides.
- **Consistent.** Our modules show the pattern: the same manifest fields, settings, permissions, data storage,
  logging, errors and look. Where two of our modules do the same thing differently, bring them to one way.
- **Documented and tested.** The WittyModule kit documents every extension point and shared-feature contract, with a
  template module that uses them, and its tests check that a module made only from the public API works.

## The apps too

This applies to every WittyMediaClient app (Apple, Android, TV, desktop) as much as to the server and the web app.
The aim is a real ecosystem: a module, ours or anyone's, should reach every app without anyone having to update
the apps.

- A module reaches the apps through the same extension points, described by the server (server-driven pages and
  components). Each app draws them, and draws them the same way on every platform.
- An app holds no code written for one particular module. Where a module needs something an app can't do yet, add a
  general component or extension point to every app, and document it for everyone.
- Shared features and a module's settings, menus and actions show up in the apps the way they do on the web.
- A module states which host and app versions it needs. An app that's too old says so, never breaks.

## Where things stand

The server still has a lot built in that belongs to modules. **WittyTV** is the largest: in WittyMediaServer,
`internal/channels`, `internal/livetv`, `internal/tuner` and `web/src/pages/tv` add up to about 30,000 lines, and
about 40 server files depend on them. Disc, DVD, Blu-ray, CD, ebook and other module areas have server packages too.

## The way there

- The approved design is WittyMediaServer's `docs/plans/MODULAR-MODULES.md` (module API 5: modules own UI, APIs and
  data). Follow it, and update it when the work changes the plan.
- First list what our built-in modules need from the server. Then turn that into general extension points and
  shared features, so they're there before anything moves.
- The next module version is planned in `docs/plans/INDEPENDENT-MODULES.md`: every module wholly in its own
  repository, talking to a host only through the published contract, and able to run as its own app.
- Move one module at a time, starting with WittyTV, then the others.
- A move starts after 0.9.5-alpha, on the `alpha` branch, under the release channels plan (`RELEASE-CHANNELS.md`).
- The WittyMediaClient apps must keep working throughout: whatever a client calls keeps answering, now served
  by the module.
